//! Out-of-process optimising compiler (`JDRUBY_JIT_SERVER`, default on).
//!
//! Why: libLLVM mapped in a process costs ~53 MB of RSS (46 MB of text that
//! compiling touches + 5 MB relocated data) plus its heap; measured on
//! bench/micro/fib.rb: 86 MB peak vs 19 MB interpreter-only. The parent
//! emits textual LLVM IR (`emit`, no libLLVM needed), a child process
//! (`jdruby --compile-server`) parses, optimises and generates a relocatable
//! object, and the parent links it itself (`oop_link`). The parent never
//! maps libLLVM.
//!
//! Process model: spawned lazily on the first compile via an intermediate
//! process that re-spawns the real server and exits, so the server is not a
//! child of the Ruby process (`Process.wait` never sees it). One server per
//! process; a `Kernel#fork` child notices the pid change and starts its own.
//! The server exits on EOF (the parent died) or after `JDRUBY_JIT_SERVER_IDLE`
//! seconds without work (default 3: it holds ~60 MB while alive); the client
//! respawns it on the next request. If the server cannot be reached twice
//! in a row the compile fails (the code stays in the interpreter / baseline
//! tier); `JDRUBY_JIT_SERVER_FALLBACK=1` compiles in-process instead.
//!
//! Protocol over a socketpair (the server's stdin/stdout): request
//! `"JDCS" cg_level opt light dump len:u32 text`, reply `status:u8 len:u32
//! bytes` (status 0 = object file, 1 = compile error text).

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};
use std::sync::Mutex;
use std::time::Duration;

extern "C" {
    fn getpid() -> i32;
    fn close(fd: i32) -> i32;
}

/// Environment marker of the server process (with `--compile-server`).
pub const ENV: &str = "JDRUBY_CS";

/// Whether the out-of-process compiler is on (`JDRUBY_JIT_SERVER=0`: off).
pub fn enabled() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_JIT_SERVER").as_deref() != Ok("0"))
}

fn log() -> bool {
    std::env::var_os("JDRUBY_JIT_SERVER_LOG").is_some()
}

/// `jdruby --compile-server` entry, called first thing by the driver when
/// `JDRUBY_CS` is set. `1`: intermediate (spawn the real server, exit);
/// `2`: serve on stdin/stdout. Never returns.
pub fn server_main() -> ! {
    if std::env::var(ENV).as_deref() == Ok("1") {
        let r = std::process::Command::new("/proc/self/exe").arg("--compile-server").env(ENV, "2").spawn();
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
    serve();
    std::process::exit(0)
}

fn idle() -> Duration {
    let s = std::env::var("JDRUBY_JIT_SERVER_IDLE").ok().and_then(|v| v.parse().ok()).unwrap_or(3u64);
    Duration::from_secs(s.max(1))
}

fn serve() {
    // cg29: the server runs below the Ruby process's priority so that it
    // only takes idle cycles when request threads saturate the cores
    // (`JDRUBY_JIT_SERVER_NICE`, default 10, 0 = same priority)
    let nice: i32 = std::env::var("JDRUBY_JIT_SERVER_NICE").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    if nice != 0 {
        extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
            fn getpriority(which: i32, who: u32) -> i32;
        }
        unsafe { setpriority(0, 0, (getpriority(0, 0) + nice).min(19)) };
    }
    let s = unsafe { UnixStream::from_raw_fd(0) };
    let mut out = unsafe { UnixStream::from_raw_fd(1) };
    let _ = s.set_read_timeout(Some(idle()));
    let mut inp = &s;
    let mut tms: Tms = vec![];
    loop {
        let mut h = [0u8; 12];
        if inp.read_exact(&mut h).is_err() || &h[..4] != b"JDCS" {
            return; // EOF (parent gone), idle timeout or garbage
        }
        let (cgl, opt, light, dump) = (h[4] as u32, h[5] as u32, h[6] != 0, h[7] != 0);
        let n = u32::from_le_bytes(h[8..12].try_into().unwrap()) as usize;
        let mut text = vec![0u8; n];
        let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        if inp.read_exact(&mut text).is_err() {
            return;
        }
        let _ = s.set_read_timeout(Some(idle()));
        let r = object(&mut tms, &text, cgl, opt, light, dump);
        let (st, body) = match r {
            Ok(b) => (0u8, b),
            Err(e) => (1u8, e.into_bytes()),
        };
        let mut hdr = vec![st];
        hdr.extend((body.len() as u32).to_le_bytes());
        if out.write_all(&hdr).is_err() || out.write_all(&body).is_err() {
            return;
        }
    }
}

type Tms = Vec<(u32, inkwell::targets::TargetMachine)>;

/// Parse + optimise + codegen of one module to an ELF object: the server's
/// work (static relocation model, large code model: the code MCJIT makes).
fn object(tms: &mut Tms, text: &[u8], cgl: u32, opt: u32, light: bool, dump: bool) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(text).map_err(|_| "IR not UTF-8".to_string())?;
    if !tms.iter().any(|t| t.0 == cgl) {
        let t = std::time::Instant::now();
        tms.push((cgl, crate::machine_cm(cgl, inkwell::targets::RelocMode::Static, inkwell::targets::CodeModel::Large)?));
        if std::env::var_os("JDRUBY_CGTIME").is_some() {
            eprintln!("jdruby compile server: LLVM load + target init {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        }
    }
    if text.is_empty() {
        return Ok(vec![]); // warm-up request
    }
    let tm = &tms.iter().find(|t| t.0 == cgl).unwrap().1;
    let ctx = inkwell::context::Context::create();
    let m = crate::parse_opt(&ctx, text, tm, opt, light)?;
    if dump {
        eprintln!("{}", m.print_to_string().to_string());
    }
    if std::env::var("JDRUBY_JIT_MCJIT_TM").as_deref() == Ok("0") {
        let b = tm.write_to_memory_buffer(&m, inkwell::targets::FileType::Object).map_err(|e| e.to_string())?;
        return Ok(b.as_slice().to_vec());
    }
    unsafe { emit_mcjit(m.as_mut_ptr(), cgl) }
}

/// Code generation with the target machine of an MCJIT engine (one per
/// level, kept for the server's life): the same instruction selection as
/// the in-process JIT. Measured: a `TargetMachine` made through the C API
/// for the host (or generic) CPU selects different code for the same IR
/// (e.g. 16-byte vector loads of argument arrays the caller just wrote with
/// 8-byte stores: store-forwarding stalls), float_annot 0.16 -> 0.25 s.
pub(crate) unsafe fn emit_mcjit(m: inkwell::llvm_sys::prelude::LLVMModuleRef, cgl: u32) -> Result<Vec<u8>, String> {
    use inkwell::llvm_sys::core::*;
    use inkwell::llvm_sys::execution_engine::*;
    use inkwell::llvm_sys::target_machine::*;
    thread_local!(static TMS: std::cell::RefCell<Vec<(u32, usize)>> = const { std::cell::RefCell::new(vec![]) });
    let tm = TMS.with(|t| -> Result<usize, String> {
        if let Some(&(_, tm)) = t.borrow().iter().find(|x| x.0 == cgl) {
            return Ok(tm);
        }
        LLVMLinkInMCJIT();
        let ctx = LLVMContextCreate();
        let em = LLVMModuleCreateWithNameInContext(c"jd_cs_tm".as_ptr(), ctx);
        let mut ee: LLVMExecutionEngineRef = std::ptr::null_mut();
        let mut err: *mut std::ffi::c_char = std::ptr::null_mut();
        if LLVMCreateJITCompilerForModule(&mut ee, em, cgl, &mut err) != 0 {
            return Err("compile server: cannot create MCJIT target machine".into());
        }
        // the engine (and so its target machine) lives as long as the server
        let tm = LLVMGetExecutionEngineTargetMachine(ee) as usize;
        t.borrow_mut().push((cgl, tm));
        Ok(tm)
    })?;
    let mut err: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut buf: inkwell::llvm_sys::prelude::LLVMMemoryBufferRef = std::ptr::null_mut();
    if LLVMTargetMachineEmitToMemoryBuffer(tm as LLVMTargetMachineRef, m, LLVMCodeGenFileType::LLVMObjectFile, &mut err, &mut buf) != 0 {
        let e = if err.is_null() { "codegen failed".to_string() } else { std::ffi::CStr::from_ptr(err).to_string_lossy().into_owned() };
        return Err(e);
    }
    let p = LLVMGetBufferStart(buf) as *const u8;
    let n = LLVMGetBufferSize(buf);
    let v = std::slice::from_raw_parts(p, n).to_vec();
    LLVMDisposeMemoryBuffer(buf);
    Ok(v)
}

struct Conn {
    s: UnixStream,
}

struct Slot {
    pid: i32,
    fd: AtomicI32,
    conn: Mutex<Option<Conn>>,
}

static SLOT: AtomicPtr<Slot> = AtomicPtr::new(std::ptr::null_mut());

/// This process's slot (a fork child gets a new one: the old mutex may be
/// held by a thread that does not exist in the child, and the old socket is
/// shared with the parent).
fn slot() -> &'static Slot {
    let me = unsafe { getpid() };
    let cur = SLOT.load(Ordering::Acquire);
    if !cur.is_null() && unsafe { (*cur).pid } == me {
        return unsafe { &*cur };
    }
    let new = Box::into_raw(Box::new(Slot { pid: me, fd: AtomicI32::new(-1), conn: Mutex::new(None) }));
    match SLOT.compare_exchange(cur, new, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {
            if !cur.is_null() {
                // inherited from the parent across fork: close our copy so
                // the parent's server still sees EOF when the parent exits
                let fd = unsafe { (*cur).fd.load(Ordering::Relaxed) };
                if fd >= 0 {
                    unsafe { close(fd) };
                }
            }
            unsafe { &*new }
        }
        Err(other) => {
            drop(unsafe { Box::from_raw(new) });
            unsafe { &*other }
        }
    }
}

fn spawn() -> Result<Conn, String> {
    let ts = std::time::Instant::now();
    let (mine, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    let t2 = theirs.try_clone().map_err(|e| e.to_string())?;
    let t0: OwnedFd = theirs.into();
    let t1: OwnedFd = t2.into();
    // JDRUBY_JIT_SERVER_EXE: another server binary (tests: a missing one)
    let exe = std::env::var("JDRUBY_JIT_SERVER_EXE").unwrap_or_else(|_| "/proc/self/exe".into());
    let mut c = std::process::Command::new(exe)
        .arg("--compile-server")
        .env(ENV, "1")
        .stdin(t0)
        .stdout(t1)
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .map_err(|e| format!("compile server: {e}"))?;
    let st = c.wait().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("compile server: could not start".into());
    }
    // a stuck server must not hang the compiling thread forever
    let _ = mine.set_read_timeout(Some(Duration::from_secs(120)));
    if log() || std::env::var_os("JDRUBY_CGTIME").is_some() {
        eprintln!("jdruby: compile server started ({:.1} ms)", ts.elapsed().as_secs_f64() * 1e3);
    }
    Ok(Conn { s: mine })
}

/// Starts the server and has it load LLVM now, on a background thread, so
/// that the first real compile does not wait for it.
pub fn prestart(cgl: u32) {
    // with the code cache on, a warm run may need no server at all
    if !enabled() || std::env::var("JDRUBY_JIT_CACHE").as_deref() != Ok("0") {
        return;
    }
    let _ = std::thread::Builder::new().name("jd-cs-start".into()).spawn(move || {
        let _ = compile("", cgl, 0, false, false);
    });
}

/// `JDRUBY_JIT_SERVER_FALLBACK=1`: when the server is unreachable, compile
/// in-process (debugging only: maps libLLVM). Default: the compile fails and
/// the function stays in the interpreter / baseline tier.
pub fn local_fallback() -> bool {
    std::env::var("JDRUBY_JIT_SERVER_FALLBACK").as_deref() == Ok("1")
}

/// Outcome of a remote compile.
pub enum Reply {
    Object(Vec<u8>),
    /// LLVM rejected the module (same as an in-process compile error).
    Error(String),
}

fn send(c: &mut Conn, req: &[u8]) -> std::io::Result<Reply> {
    // MSG_NOSIGNAL: a dead server must not kill us with SIGPIPE
    extern "C" {
        fn send(fd: i32, b: *const u8, n: usize, flags: i32) -> isize;
    }
    let fd = c.s.as_raw_fd();
    let mut off = 0;
    while off < req.len() {
        let n = unsafe { send(fd, req[off..].as_ptr(), req.len() - off, 0x4000) };
        if n <= 0 {
            let e = std::io::Error::last_os_error();
            if n < 0 && e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        off += n as usize;
    }
    let mut h = [0u8; 5];
    c.s.read_exact(&mut h)?;
    let n = u32::from_le_bytes(h[1..5].try_into().unwrap()) as usize;
    let mut b = vec![0u8; n];
    c.s.read_exact(&mut b)?;
    Ok(if h[0] == 0 { Reply::Object(b) } else { Reply::Error(String::from_utf8_lossy(&b).into_owned()) })
}

/// Compiles `text` in the server (spawning or respawning it as needed).
/// `Err` = the server is unreachable (caller falls back to in-process).
pub fn compile(text: &str, cgl: u32, opt: u32, light: bool, dump: bool) -> Result<Reply, String> {
    // experiment: the server's code path in this process (maps libLLVM)
    if std::env::var_os("JDRUBY_JIT_SERVER_INPROC").is_some() {
        thread_local!(static TMS: std::cell::RefCell<Tms> = const { std::cell::RefCell::new(vec![]) });
        return Ok(TMS.with(|t| match object(&mut t.borrow_mut(), text.as_bytes(), cgl, opt, light, dump) {
            Ok(o) => Reply::Object(o),
            Err(e) => Reply::Error(e),
        }));
    }
    let key = if dump || text.is_empty() { None } else { cache::key(text, cgl, opt, light) };
    if let Some(o) = key.as_ref().and_then(cache::get) {
        return Ok(Reply::Object(o));
    }
    let t0 = std::time::Instant::now();
    let r = compile_remote(text, cgl, opt, light, dump)?;
    if log() && !text.is_empty() {
        // cg29: one line per server job (cache misses only): what and how long
        let names: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("define ")).filter_map(|l| l.split('@').nth(1)).map(|n| n.split('(').next().unwrap_or(n)).filter(|n| !n.starts_with("jd_")).take(4).collect();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        eprintln!("jdruby-cs-job pid={} t={:.3} ms={ms:.1} bytes={} cgl={cgl} opt={opt} light={light} key={} fns={}", unsafe { getpid() }, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0), text.len(), key.is_some(), names.join(","));
    }
    if let (Some(k), Reply::Object(o)) = (&key, &r) {
        cache::put(k, o);
    }
    Ok(r)
}

/// Persistent code cache (`JDRUBY_JIT_CACHE=0`: off): object files keyed by
/// a 128-bit hash of the module text, the compile options, the jdruby
/// binary (size + mtime: its LLVM and emitter) and the CPU, under
/// `$XDG_CACHE_HOME/jdruby-jit` or `~/.cache/jdruby-jit`. Sound because the
/// compile is a pure function of exactly that input: the object's external
/// references are resolved by the linker in the running process. A second
/// run of the same program installs its tier-2 code without starting the
/// compile server.
mod cache {
    use std::hash::{Hash, Hasher};
    use std::path::PathBuf;

    fn dir() -> Option<&'static PathBuf> {
        static D: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        D.get_or_init(|| {
            if std::env::var("JDRUBY_JIT_CACHE").as_deref() == Ok("0") {
                return None;
            }
            let base = match std::env::var_os("XDG_CACHE_HOME") {
                Some(x) if !x.is_empty() => PathBuf::from(x),
                _ => PathBuf::from(std::env::var_os("HOME")?).join(".cache"),
            };
            let d = base.join("jdruby-jit");
            std::fs::create_dir_all(&d).ok()?;
            Some(d)
        })
        .as_ref()
    }

    /// Everything outside the module text that changes the generated code.
    fn context() -> &'static str {
        static C: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        C.get_or_init(|| {
            let mut s = String::new();
            if let Ok(m) = std::fs::metadata("/proc/self/exe") {
                use std::os::unix::fs::MetadataExt;
                s += &format!("exe {} {} {};", m.len(), m.mtime(), m.mtime_nsec());
            }
            if let Ok(c) = std::fs::read_to_string("/proc/cpuinfo") {
                for l in c.lines().filter(|l| l.starts_with("model name") || l.starts_with("flags")).take(2) {
                    s += l;
                }
            }
            for v in ["JDRUBY_PIPE", "JDRUBY_LLVM_OPTS", "JDRUBY_JIT_MCJIT_TM", "JDRUBY_LIGHT"] {
                s += &format!(";{v}={:?}", std::env::var_os(v));
            }
            s
        })
    }

    pub fn key(text: &str, cgl: u32, opt: u32, light: bool) -> Option<String> {
        dir()?;
        let h = |salt: u64| {
            let mut x = std::collections::hash_map::DefaultHasher::new();
            salt.hash(&mut x);
            context().hash(&mut x);
            (cgl, opt, light).hash(&mut x);
            text.hash(&mut x);
            x.finish()
        };
        Some(format!("{:016x}{:016x}-{}", h(1), h(2), text.len()))
    }

    /// crash1: entries end with a trailer `JDOC len(u64) sum(u64)` over the
    /// object bytes; a truncated, corrupt or pre-trailer file is a miss (it
    /// is native code: running a damaged one could do anything).
    const TRAILER: usize = 20;
    fn sum(o: &[u8]) -> u64 {
        let mut x = std::collections::hash_map::DefaultHasher::new();
        o.hash(&mut x);
        x.finish()
    }
    pub(super) fn seal(o: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(o.len() + TRAILER);
        v.extend_from_slice(o);
        v.extend_from_slice(b"JDOC");
        v.extend_from_slice(&(o.len() as u64).to_le_bytes());
        v.extend_from_slice(&sum(o).to_le_bytes());
        v
    }
    pub(super) fn unseal(mut f: Vec<u8>) -> Option<Vec<u8>> {
        let n = f.len().checked_sub(TRAILER)?;
        let t = &f[n..];
        if &t[..4] != b"JDOC" || u64::from_le_bytes(t[4..12].try_into().ok()?) != n as u64 {
            return None;
        }
        let s = u64::from_le_bytes(t[12..20].try_into().ok()?);
        f.truncate(n);
        (f.len() > 64 && &f[..4] == b"\x7fELF" && sum(&f) == s).then_some(f)
    }

    pub fn get(k: &String) -> Option<Vec<u8>> {
        unseal(std::fs::read(dir()?.join(format!("{k}.o"))).ok()?)
    }

    /// Entries kept (`JDRUBY_JIT_CACHE_MAX`); above it the oldest half goes
    /// (checked once per process, at its first store). Objects are ~5-20 KB.
    fn prune(d: &std::path::Path) {
        let max: usize = std::env::var("JDRUBY_JIT_CACHE_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(4000);
        // cg27: the scan (metadata of up to thousands of entries) runs at most
        // every 10 minutes per directory (stamp file), not in every process
        let stamp = d.join(".prune-stamp");
        if std::env::var("JDRUBY_HIR_PRUNE_ALWAYS").as_deref() != Ok("1")
            && std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a < std::time::Duration::from_secs(600))
        {
            return;
        }
        let _ = std::fs::write(&stamp, b"");
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        if v.len() <= max {
            return;
        }
        v.sort();
        for (_, p) in &v[..v.len() - max / 2] {
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn put(k: &str, o: &[u8]) {
        let Some(d) = dir() else { return };
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| prune(d));
        // per process and thread: two compile threads must not share a temp file
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = d.join(format!("{k}.{}.{seq}.tmp", std::process::id()));
        if std::fs::write(&tmp, seal(o)).is_ok() && std::fs::rename(&tmp, d.join(format!("{k}.o"))).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn compile_remote(text: &str, cgl: u32, opt: u32, light: bool, dump: bool) -> Result<Reply, String> {
    let mut req = Vec::with_capacity(text.len() + 12);
    req.extend(b"JDCS");
    req.extend([cgl as u8, opt as u8, light as u8, dump as u8]);
    req.extend((text.len() as u32).to_le_bytes());
    req.extend(text.as_bytes());
    let sl = slot();
    let mut g = sl.conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut last = String::new();
    for _ in 0..2 {
        if g.is_none() {
            match spawn() {
                Ok(c) => {
                    sl.fd.store(c.s.as_raw_fd(), Ordering::Relaxed);
                    *g = Some(c);
                }
                Err(e) => {
                    last = e;
                    continue;
                }
            }
        }
        match send(g.as_mut().unwrap(), &req) {
            Ok(r) => return Ok(r),
            Err(e) => {
                // died, idled out or hung: drop it (EOF makes it exit) and retry
                if log() {
                    eprintln!("jdruby: compile server lost ({e}), restarting");
                }
                last = e.to_string();
                sl.fd.store(-1, Ordering::Relaxed);
                *g = None;
            }
        }
    }
    Err(format!("compile server unavailable: {last}"))
}

#[cfg(test)]
mod crash1_tests {
    /// crash1: every truncation and every single-byte corruption of a cached
    /// object is rejected (a damaged .o must be a miss, never linked).
    #[test]
    fn jit_cache_rejects_corrupt_entries() {
        let mut o = b"\x7fELF".to_vec();
        o.extend((0..200u32).map(|i| (i * 7) as u8));
        let s = super::cache::seal(&o);
        assert_eq!(super::cache::unseal(s.clone()).as_deref(), Some(&o[..]));
        assert!(super::cache::unseal(o.clone()).is_none(), "entry without trailer");
        for n in 0..s.len() {
            assert!(super::cache::unseal(s[..n].to_vec()).is_none(), "truncated at {n}");
        }
        for i in 0..s.len() {
            let mut c = s.clone();
            c[i] ^= 0x41;
            assert!(super::cache::unseal(c).is_none(), "byte {i} flipped");
        }
    }
}
