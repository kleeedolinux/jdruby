//! Baseline tier support (ADR-0004 draft): a minimal x86-64 assembler with
//! label fixups and executable code memory that is never writable and
//! executable through the same mapping (W^X).
//!
//! The translator from interpreter ops to machine code lives in
//! `jdruby-interp/src/baseline.rs` (it needs the interpreter's types); this
//! crate knows nothing about Ruby.
//!
//! Code memory: chunks of a `memfd` mapped twice, once read-write (where the
//! assembler output is copied) and once read-execute (where it runs). New
//! code goes into fresh bytes only, so code that is running is never touched
//! and no page is ever RWX. Other targets (aarch64...): `supported()` is
//! false and the tier is off.

pub mod x64;

/// Whether this target has a baseline back end.
pub const fn supported() -> bool {
    cfg!(all(target_arch = "x86_64", target_os = "linux"))
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod mem {
    use std::ffi::{c_int, c_long, c_void};
    extern "C" {
        fn memfd_create(name: *const i8, flags: u32) -> c_int;
        fn ftruncate(fd: c_int, len: c_long) -> c_int;
        fn mmap(a: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: c_long) -> *mut c_void;
        fn close(fd: c_int) -> c_int;
        fn getpid() -> c_int;
        fn munmap(a: *mut c_void, len: usize) -> c_int;
    }
    fn keep_rw() -> bool {
        static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *T.get_or_init(|| std::env::var("JDRUBY_BASELINE_KEEP_RW").is_ok_and(|v| v == "1"))
    }
    const PROT_READ: c_int = 1;
    const PROT_WRITE: c_int = 2;
    const PROT_EXEC: c_int = 4;
    const MAP_SHARED: c_int = 1;
    const MFD_CLOEXEC: u32 = 1;
    const CHUNK: usize = 1 << 20;

    struct Chunk {
        rw: *mut u8,
        rx: *mut u8,
        len: usize,
        used: usize,
        /// Process that maps it writable (see `install`).
        pid: c_int,
    }
    unsafe impl Send for Chunk {}

    pub struct Stats {
        pub bytes: usize,
        pub mapped: usize,
        pub funcs: usize,
    }

    static CUR: std::sync::Mutex<(Option<Chunk>, usize, usize, usize)> = std::sync::Mutex::new((None, 0, 0, 0));

    unsafe fn new_chunk(len: usize) -> Option<Chunk> {
        let fd = memfd_create(c"jdruby-baseline".as_ptr(), MFD_CLOEXEC);
        if fd < 0 {
            return None;
        }
        if ftruncate(fd, len as c_long) != 0 {
            close(fd);
            return None;
        }
        let rw = mmap(std::ptr::null_mut(), len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        let rx = mmap(std::ptr::null_mut(), len, PROT_READ | PROT_EXEC, MAP_SHARED, fd, 0);
        close(fd);
        if rw as isize == -1 || rx as isize == -1 {
            return None;
        }
        Some(Chunk { rw: rw as *mut u8, rx: rx as *mut u8, len, used: 0, pid: getpid() })
    }

    /// Copies position-independent `code` into executable memory; returns
    /// its address (None: no memory, the caller keeps interpreting).
    pub fn install(code: &[u8]) -> Option<usize> {
        let mut g = CUR.lock().unwrap_or_else(|e| e.into_inner());
        let need = (code.len() + 15) & !15;
        // A forked child shares the chunk's memfd pages with its parent
        // (MAP_SHARED): both would append at the same offset and overwrite
        // each other's code (cg18: activerecord reaper_test, fork + threads).
        // The child takes a fresh chunk; the old one stays mapped for the
        // code it already has and is never written again by this process.
        let pid = unsafe { getpid() };
        let fits = g.0.as_ref().is_some_and(|c| c.pid == pid && c.used + need <= c.len);
        if !fits {
            let len = need.max(CHUNK).next_multiple_of(4096);
            let c = unsafe { new_chunk(len)? };
            g.2 += len;
            // the old chunk stays mapped executable (its code may run), but
            // its writable view goes: it is never written again, and VmRSS
            // counts the memfd pages once per mapping (rt25: Rails 13.3 MB
            // resident for 6.4 MB of code). JDRUBY_BASELINE_KEEP_RW=1 keeps it.
            if let Some(old) = g.0.replace(c) {
                if !keep_rw() {
                    unsafe { munmap(old.rw as *mut c_void, old.len) };
                }
            }
        }
        let c = g.0.as_mut().unwrap();
        let off = c.used;
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), c.rw.add(off), code.len()) };
        c.used += need;
        let at = c.rx as usize + off;
        g.1 += code.len();
        g.3 += 1;
        Some(at)
    }

    pub fn stats() -> Stats {
        let g = CUR.lock().unwrap_or_else(|e| e.into_inner());
        Stats { bytes: g.1, mapped: g.2, funcs: g.3 }
    }
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
mod mem {
    pub struct Stats {
        pub bytes: usize,
        pub mapped: usize,
        pub funcs: usize,
    }
    pub fn install(_code: &[u8]) -> Option<usize> {
        None
    }
    pub fn stats() -> Stats {
        Stats { bytes: 0, mapped: 0, funcs: 0 }
    }
}

pub use mem::{install, stats, Stats};

/// `JDRUBY_PERFMAP=1`: whether JIT code ranges are appended to
/// `/tmp/perf-<pid>.map` (perf's JIT symbol file) so `perf report` names them.
pub fn perf_map_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_PERFMAP").is_ok_and(|v| v != "0"))
}

/// Appends `addr len name` to `/tmp/perf-<pid>.map` (no-op unless
/// `perf_map_on()`). One write per line, so concurrent writers interleave
/// whole lines.
pub fn perf_map(addr: usize, len: usize, name: &str) {
    if !perf_map_on() || len == 0 {
        return;
    }
    use std::io::Write;
    let path = format!("/tmp/perf-{}.map", std::process::id());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let name: String = name.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
        let _ = f.write_all(format!("{addr:x} {len:x} {name}\n").as_bytes());
    }
}

#[cfg(all(test, target_arch = "x86_64", target_os = "linux"))]
mod tests {
    use super::x64::*;

    #[test]
    fn add_and_branch() {
        // fn(a, b) -> if a < b { a + b } else { a - b }
        let mut a = Asm::new();
        let els = a.label();
        a.cmp_rr(RDI, RSI);
        a.jcc(Cc::GE, els);
        a.mov_rr(RAX, RDI);
        a.add_rr(RAX, RSI);
        a.ret();
        a.bind(els);
        a.mov_rr(RAX, RDI);
        a.sub_rr(RAX, RSI);
        a.ret();
        let p = super::install(&a.finish()).unwrap();
        let f: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(p) };
        assert_eq!(f(2, 5), 7);
        assert_eq!(f(9, 5), 4);
    }

    #[test]
    fn memory_and_calls() {
        extern "C" fn twice(x: i64) -> i64 {
            x * 2
        }
        // fn(p: *mut i64) { p[3] = twice(p[1]) * p[2] + 7; return p[3] }
        let mut a = Asm::new();
        a.push(RBX);
        a.push(R12);
        a.push(R13);
        a.mov_rr(R12, RDI);
        a.load(RDI, R12, 8);
        a.mov_ri(RAX, twice as usize as u64);
        a.call_r(RAX);
        a.load(RCX, R12, 16);
        a.imul_rr(RAX, RCX);
        a.add_ri(RAX, 7);
        a.store(R12, 24, RAX);
        a.store_i32(R12, 32, -1);
        a.store32_i(R12, 40, 0x1234);
        a.load(RAX, R12, 24);
        a.pop(R13);
        a.pop(R12);
        a.pop(RBX);
        a.ret();
        let p = super::install(&a.finish()).unwrap();
        let f: extern "C" fn(*mut i64) -> i64 = unsafe { std::mem::transmute(p) };
        let mut v = [0i64, 5, 3, 0, 0, 0];
        assert_eq!(f(v.as_mut_ptr()), 37);
        assert_eq!(v[3], 37);
        assert_eq!(v[4], -1);
        assert_eq!(v[5] as u32, 0x1234);
    }

    #[test]
    fn overflow_cmov_sar() {
        // fn(a, b) -> a + b, or 0 on overflow; fn2(a, b) -> (a < b) ? 20 : 0 ; sar
        let mut a = Asm::new();
        let ov = a.label();
        a.mov_rr(RAX, RDI);
        a.add_rr(RAX, RSI);
        a.jcc(Cc::O, ov);
        a.ret();
        a.bind(ov);
        a.mov_ri(RAX, 0);
        a.ret();
        let p = super::install(&a.finish()).unwrap();
        let f: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(p) };
        assert_eq!(f(1, 2), 3);
        assert_eq!(f(i64::MAX, 1), 0);
        let mut a = Asm::new();
        a.mov_ri(RAX, 0);
        a.mov_ri(RCX, 20);
        a.cmp_rr(RDI, RSI);
        a.cmov(Cc::L, RAX, RCX);
        a.sar_ri(RAX, 1);
        a.test_ri(RAX, -1);
        a.ret();
        let p = super::install(&a.finish()).unwrap();
        let g: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(p) };
        assert_eq!(g(1, 2), 10);
        assert_eq!(g(3, 2), 0);
    }

    fn ret_const(v: i32) -> usize {
        let mut a = Asm::new();
        a.mov_ri(RAX, v as u64);
        a.ret();
        super::install(&a.finish()).unwrap()
    }

    /// cg18: code installed by the parent after a fork must survive the
    /// child's installs (the memfd chunk is MAP_SHARED between them).
    #[test]
    fn fork_child_does_not_overwrite_parent_code() {
        extern "C" {
            fn fork() -> i32;
            fn waitpid(pid: i32, st: *mut i32, opt: i32) -> i32;
            fn _exit(c: i32) -> !;
        }
        ret_const(0); // the chunk exists before the fork
        let pid = unsafe { fork() };
        assert!(pid >= 0);
        if pid == 0 {
            // child: wait until the parent installed, then install ours
            std::thread::sleep(std::time::Duration::from_millis(200));
            for _ in 0..4 {
                ret_const(2);
            }
            unsafe { _exit(0) }
        }
        let p = ret_const(1);
        let mut st = 0;
        unsafe { waitpid(pid, &mut st, 0) };
        let f: extern "C" fn() -> i64 = unsafe { std::mem::transmute(p) };
        assert_eq!(f(), 1, "the forked child overwrote the parent's code");
    }

    fn run2(a: Asm) -> extern "C" fn(i64, i64) -> i64 {
        let p = super::install(&a.finish()).unwrap();
        unsafe { std::mem::transmute(p) }
    }

    #[test]
    fn div_shift_bits() {
        // (a / b) * 1000 + (a % b) with idiv
        let mut a = Asm::new();
        a.mov_rr(RAX, RDI);
        a.mov_rr(R11, RSI);
        a.cqo();
        a.idiv_r(R11);
        a.mov_rr(R8, RDX);
        a.mov_ri(RCX, 1000);
        a.imul_rr(RAX, RCX);
        a.add_rr(RAX, R8);
        a.ret();
        let f = run2(a);
        assert_eq!(f(17, 5), 3002);
        assert_eq!(f(-17, 5), -3002);
        // a >> b (cl), a << 3, ror/rol round trip, or/xor/and
        let mut a = Asm::new();
        a.mov_rr(RAX, RDI);
        a.mov_rr(RCX, RSI);
        a.sar_cl(RAX);
        a.shl_ri(RAX, 3);
        a.ror_ri(RAX, 7);
        a.rol_ri(RAX, 7);
        a.mov_ri(R9, 1);
        a.shl_cl(R9);
        a.or_rr(RAX, R9);
        a.xor_rr(RAX, R9);
        a.shr_ri(RAX, 1);
        a.ret();
        let g = run2(a);
        let want = |x: i64, k: u32| (((((x >> k) << 3) | (1 << k)) ^ (1 << k)) as u64 >> 1) as i64;
        assert_eq!(g(-64, 2), want(-64, 2));
        assert_eq!(g(1000, 3), want(1000, 3));
    }

    #[test]
    fn sse_and_byte_ops() {
        // f64 bits: (a + b) * a / b - b, and (a < b) via ucomisd
        let mut a = Asm::new();
        a.movq_xr(0, RDI);
        a.movq_xr(1, RSI);
        a.movq_xr(2, RDI);
        a.sd_op(0x58, 0, 1);
        a.sd_op(0x59, 0, 2);
        a.sd_op(0x5e, 0, 1);
        a.sd_op(0x5c, 0, 1);
        a.movq_rx(RAX, 0);
        a.ret();
        let f = run2(a);
        let (x, y) = (3.5f64, 0.25f64);
        assert_eq!(f(x.to_bits() as i64, y.to_bits() as i64) as u64, ((x + y) * x / y - y).to_bits());
        let mut a = Asm::new();
        a.mov_ri(RAX, 0);
        a.mov_ri(RDX, 1);
        a.movq_xr(0, RDI);
        a.cvtsi2sd(1, RSI);
        a.ucomisd(1, 0);
        a.cmov(Cc::A, RAX, RDX);
        a.ret();
        let g = run2(a);
        assert_eq!(g(2.5f64.to_bits() as i64, 3), 1);
        assert_eq!(g(3.5f64.to_bits() as i64, 3), 0);
        assert_eq!(g(f64::NAN.to_bits() as i64, 3), 0);
        // byte / dword memory ops on [rdi]
        let mut a = Asm::new();
        let ne = a.label();
        a.store8_i(RDI, 1, 7);
        a.cmp8_mi(RDI, 1, 7);
        a.jcc(Cc::NE, ne);
        a.add_mi(RDI, 8, 5);
        a.mov_ri(RAX, 9);
        a.store32(RDI, 16, RAX);
        a.load32(RCX, RDI, 16);
        a.add32_ri(RCX, 1);
        a.cmp32_ri(RCX, 10);
        a.jcc(Cc::NE, ne);
        a.cmp32_mi(RDI, 16, 9);
        a.jcc(Cc::NE, ne);
        a.load(RAX, RDI, 8);
        a.ret();
        a.bind(ne);
        a.mov_ri(RAX, u64::MAX);
        a.ret();
        let p = super::install(&a.finish()).unwrap();
        let h: extern "C" fn(*mut u64) -> i64 = unsafe { std::mem::transmute(p) };
        let mut m = [0u64; 3];
        m[1] = 10;
        assert_eq!(h(m.as_mut_ptr()), 15);
        assert_eq!(m[0], 7 << 8);
    }

    #[test]
    fn local_calls_and_indirect_jump() {
        // f(x) = g(x) + 1 with g reached by call_l; jmp_r to the tail
        let mut a = Asm::new();
        let g = a.label();
        let tail = a.label();
        a.push(RBX);
        a.call_l(g);
        a.lea(RAX, RAX, 1);
        a.pop(RBX);
        a.ret();
        a.bind(g);
        a.mov_rr(RAX, RDI);
        a.ret();
        a.bind(tail);
        a.ret();
        assert!(a.offset(g) > 0);
        let f = run2(a);
        assert_eq!(f(41, 0), 42);
    }

    #[test]
    fn relaxed_branches_and_short_forms() {
        // sum of 0..x by a backward loop, a far forward branch (kept long:
        // 200 bytes of nops), a call to a label after it, byte tests
        let mut a = Asm::new();
        let top = a.label();
        let done = a.label();
        let far = a.label();
        let sub = a.label();
        let back = a.label();
        a.mov_ri(RAX, 0);
        a.mov_ri(RCX, 0);
        a.bind(top);
        a.cmp_rr(RCX, RDI);
        a.jcc(Cc::GE, done);
        a.add_rr(RAX, RCX);
        a.add_ri(RCX, 1);
        a.jmp(top);
        a.bind(done);
        a.test_ri(RSI, 1);
        a.jcc(Cc::NE, far);
        for _ in 0..50 {
            a.lea(RDX, RDX, 0x1000); // 7 bytes, no effect on the result
        }
        a.bind(back);
        a.ret();
        a.bind(far);
        a.call_l(sub);
        a.cmp32_ri(RSI, 3);
        a.jcc(Cc::NE, back);
        a.add_ri(RAX, 1000);
        a.jmp(back);
        a.bind(sub);
        a.add_ri(RAX, 100);
        a.ret();
        let before = a.len();
        a.relax();
        assert!(a.len() < before, "nothing shortened");
        let f = run2(a);
        assert_eq!(f(5, 0), 10);
        assert_eq!(f(5, 1), 110);
        assert_eq!(f(5, 3), 1110);
        assert_eq!(f(0, 0), 0);
        // test32_mi on bits of a higher byte, test_ri on sil
        let mut a = Asm::new();
        let no = a.label();
        a.push(RDI);
        a.mov_ri(RAX, 0);
        a.test32_mi(RSP, 0, 0x0400);
        a.jcc(Cc::E, no);
        a.add_ri(RAX, 1);
        a.bind(no);
        let no2 = a.label();
        a.test_ri(RSI, 0x80);
        a.jcc(Cc::E, no2);
        a.add_ri(RAX, 2);
        a.bind(no2);
        a.pop(RDI);
        a.ret();
        let f = run2(a);
        assert_eq!(f(0x400, 0x80), 3);
        assert_eq!(f(0x800, 0x100), 0);
        assert_eq!(f(0x7ff, 0x1ff), 3);
    }
}
