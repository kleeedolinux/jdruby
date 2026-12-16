//! Minimal in-process linker for the compile server's output (x86-64 ELF
//! relocatable objects; the server emits static + large code model, PIC
//! small model also links): lays out the allocatable
//! sections of one object in a fresh mapping (code | read-only + GOT |
//! read-write), applies the relocations, resolves undefined symbols through
//! the caller (runtime `jd_rt_*`, deopt entries, then the process symbol
//! table like MCJIT), and registers `.eh_frame` with the unwinder.
//!
//! The parent process never maps libLLVM: this file is all it needs to
//! install tier-2 code (see `oop_server`). The memory is never freed (as
//! with the leaked MCJIT engines of the in-process path: compiled code may
//! run on any thread until exit).

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};

extern "C" {
    fn mmap(a: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(a: *mut c_void, len: usize) -> c_int;
    fn mprotect(a: *mut c_void, len: usize, prot: c_int) -> c_int;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
}

const PAGE: usize = 4096;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXEC: u64 = 4;
const SHT_SYMTAB: u32 = 2;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;

/// A linked object: the addresses of its defined symbols.
pub struct Linked {
    pub syms: HashMap<String, usize>,
    /// Defined functions `(address, name)` (profiler).
    pub funcs: Vec<(usize, String)>,
    /// Symbol sizes of `funcs` (same order; perf map).
    pub fsizes: Vec<u64>,
    /// Bytes mapped for it.
    pub bytes: usize,
    /// Start of the mapping (code first: stubs, then the text sections).
    pub base: usize,
}

fn rd<const N: usize>(b: &[u8], o: usize) -> Result<[u8; N], String> {
    b.get(o..o + N).and_then(|s| s.try_into().ok()).ok_or_else(|| "elf: truncated".to_string())
}
fn u16_(b: &[u8], o: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(rd(b, o)?))
}
fn u32_(b: &[u8], o: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(rd(b, o)?))
}
fn u64_(b: &[u8], o: usize) -> Result<u64, String> {
    Ok(u64::from_le_bytes(rd(b, o)?))
}
fn cstr(b: &[u8], o: usize) -> Result<&str, String> {
    let s = b.get(o..).ok_or("elf: bad string")?;
    let n = s.iter().position(|&c| c == 0).ok_or("elf: bad string")?;
    std::str::from_utf8(&s[..n]).map_err(|_| "elf: bad string".to_string())
}

struct Sec {
    name: String,
    ty: u32,
    flags: u64,
    off: usize,
    size: usize,
    link: u32,
    info: u32,
    align: usize,
}

struct Sym {
    name: String,
    ty: u8,
    shndx: u16,
    value: u64,
    size: u64,
}

/// `JDRUBY_PERFMAP=1`: whether tier-2 function ranges go to the perf map.
pub fn perf_map_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_PERFMAP").is_ok_and(|v| v != "0"))
}

/// Appends `(address, size, name)` lines to `/tmp/perf-<pid>.map` (same
/// file and format as the baseline tier's).
pub fn perf_map_funcs(funcs: &[(usize, u64, String)]) {
    if !perf_map_on() {
        return;
    }
    use std::fmt::Write as _;
    use std::io::Write as _;
    let mut s = String::new();
    for (a, n, name) in funcs {
        if *n > 0 {
            let name: String = name.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
            let _ = writeln!(s, "{a:x} {n:x} t2:{name}");
        }
    }
    if s.is_empty() {
        return;
    }
    let path = format!("/tmp/perf-{}.map", std::process::id());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(s.as_bytes());
    }
}

fn align(x: usize, a: usize) -> usize {
    (x + a.max(1) - 1) & !(a.max(1) - 1)
}

/// Where to ask for the mapping: close to our own text, so that calls into
/// the runtime fit a 32-bit displacement (no stub). Only a hint.
fn near_hint() -> usize {
    if std::env::var("JDRUBY_JIT_NEAR").as_deref() == Ok("0") {
        return 0;
    }
    let me = near_hint as usize;
    (me + (256 << 20)) & !(PAGE - 1)
}

fn text_align() -> usize {
    static A: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *A.get_or_init(|| std::env::var("JDRUBY_JIT_TEXT_ALIGN").ok().and_then(|v| v.parse().ok()).filter(|a: &usize| a.is_power_of_two()).unwrap_or(64))
}

fn fits32(v: i64) -> bool {
    v >= i32::MIN as i64 && v <= i32::MAX as i64
}

/// Links `obj`. `resolve` gives the address of an undefined symbol.
pub fn link(obj: &[u8], resolve: &dyn Fn(&str) -> Option<usize>) -> Result<Linked, String> {
    if obj.len() < 64 || &obj[..4] != b"\x7fELF" || obj[4] != 2 || u16_(obj, 18)? != 62 {
        return Err("elf: not an x86-64 ELF64 object".into());
    }
    let shoff = u64_(obj, 0x28)? as usize;
    let shentsize = u16_(obj, 0x3a)? as usize;
    let shnum = u16_(obj, 0x3c)? as usize;
    let shstrndx = u16_(obj, 0x3e)? as usize;
    let mut raw = vec![];
    for i in 0..shnum {
        let h = shoff + i * shentsize;
        raw.push((
            u32_(obj, h)?,
            Sec {
                name: String::new(),
                ty: u32_(obj, h + 4)?,
                flags: u64_(obj, h + 8)?,
                off: u64_(obj, h + 24)? as usize,
                size: u64_(obj, h + 32)? as usize,
                link: u32_(obj, h + 40)?,
                info: u32_(obj, h + 44)?,
                align: u64_(obj, h + 48)? as usize,
            },
        ));
    }
    let stroff = raw.get(shstrndx).ok_or("elf: no shstrtab")?.1.off;
    let mut secs = vec![];
    for (n, mut s) in raw {
        s.name = cstr(obj, stroff + n as usize)?.to_string();
        secs.push(s);
    }
    // symbols
    let st = secs.iter().find(|s| s.ty == SHT_SYMTAB).ok_or("elf: no symtab")?;
    let strtab = secs.get(st.link as usize).ok_or("elf: no strtab")?.off;
    let mut syms = vec![];
    for i in 0..st.size / 24 {
        let o = st.off + i * 24;
        syms.push(Sym {
            name: cstr(obj, strtab + u32_(obj, o)? as usize)?.to_string(),
            ty: obj[o + 4] & 0xf,
            shndx: u16_(obj, o + 6)?,
            value: u64_(obj, o + 8)?,
            size: u64_(obj, o + 16)?,
        });
    }
    let nundef = syms.iter().filter(|s| s.shndx == 0).count();
    // layout: code | ro (+ GOT) | rw
    let mut off = vec![usize::MAX; secs.len()];
    let kind = |s: &Sec| if s.flags & SHF_EXEC != 0 { 0 } else if s.flags & SHF_WRITE != 0 { 2 } else { 1 };
    let mut ends = [0usize; 3];
    let mut eh = None;
    for k in 0..3 {
        let mut at = if k == 0 { 0 } else { align(ends[k - 1], PAGE) };
        if k == 0 {
            // stubs first: 16 bytes per undefined symbol
            at = nundef * 16;
        }
        for (i, s) in secs.iter().enumerate() {
            if s.flags & SHF_ALLOC == 0 || kind(s) != k || s.size == 0 {
                continue;
            }
            // code at cache-line starts (`JDRUBY_JIT_TEXT_ALIGN`, experiments)
            let a = if k == 0 { s.align.max(text_align()) } else { s.align };
            at = align(at, a);
            off[i] = at;
            at += s.size;
            if s.name == ".eh_frame" {
                eh = Some(i);
                at += 8; // zero terminator for __register_frame
            }
        }
        if k == 1 {
            at = align(at, 8);
            // GOT: one slot per symbol, assigned on use
            ends[1] = at + syms.len() * 8;
            continue;
        }
        ends[k] = at;
    }
    let got_at = ends[1] - syms.len() * 8;
    let ro_at = align(ends[0], PAGE);
    let rw_at = align(ends[1], PAGE);
    let total = align(ends[2].max(rw_at), PAGE).max(PAGE);
    let base = unsafe {
        let p = mmap(near_hint() as *mut c_void, total, 3, 0x22, -1, 0);
        if p as isize == -1 {
            return Err("jit: mmap failed".into());
        }
        p as usize
    };
    let mem = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, total) };
    let res = (|| -> Result<Linked, String> {
        for (i, s) in secs.iter().enumerate() {
            if off[i] != usize::MAX && s.ty != SHT_NOBITS {
                let src = obj.get(s.off..s.off + s.size).ok_or("elf: section out of file")?;
                mem[off[i]..off[i] + s.size].copy_from_slice(src);
            }
        }
        // symbol addresses
        let mut addr = vec![0usize; syms.len()];
        let mut missing = vec![];
        for (i, s) in syms.iter().enumerate() {
            addr[i] = match s.shndx {
                0 if i == 0 => 0,
                0 => match resolve(&s.name) {
                    Some(a) => a,
                    None => {
                        missing.push(s.name.clone());
                        0
                    }
                },
                0xfff1 => s.value as usize,
                0xfff2 => return Err(format!("elf: common symbol {}", s.name)),
                n => match off.get(n as usize) {
                    Some(&o) if o != usize::MAX => base + o + s.value as usize,
                    _ => 0,
                },
            };
        }
        let mut stub = vec![0usize; syms.len()];
        let mut nstub = 0;
        let mut got = vec![0usize; syms.len()];
        let mut ngot = 0;
        for rs in secs.iter().filter(|s| s.ty == SHT_RELA) {
            let tgt = rs.info as usize;
            if off.get(tgt).is_none_or(|&o| o == usize::MAX) {
                continue; // relocations of a non-loaded section (debug info)
            }
            for j in 0..rs.size / 24 {
                let o = rs.off + j * 24;
                let r_off = u64_(obj, o)? as usize;
                let info = u64_(obj, o + 8)?;
                let add = u64_(obj, o + 16)? as i64;
                let (si, ty) = ((info >> 32) as usize, info as u32);
                let sym = syms.get(si).ok_or("elf: bad symbol index")?;
                let at = off[tgt] + r_off;
                let p = (base + at) as i64;
                let s = addr[si];
                if s == 0 && sym.shndx == 0 && si != 0 {
                    continue; // reported as missing below
                }
                let put32 = |mem: &mut [u8], v: i64, what: &str| -> Result<(), String> {
                    if !fits32(v) {
                        return Err(format!("elf: {what} overflow for {}", sym.name));
                    }
                    mem[at..at + 4].copy_from_slice(&(v as i32).to_le_bytes());
                    Ok(())
                };
                match ty {
                    1 => mem[at..at + 8].copy_from_slice(&((s as i64).wrapping_add(add)).to_le_bytes()),
                    24 => mem[at..at + 8].copy_from_slice(&((s as i64).wrapping_add(add) - p).to_le_bytes()),
                    2 | 4 => {
                        let mut t = s as i64;
                        if !fits32(t + add - p) && sym.shndx == 0 {
                            // far runtime function: jmp *0(%rip); .quad s
                            if stub[si] == 0 {
                                if nstub >= nundef {
                                    return Err("elf: stub table full".into());
                                }
                                let so = nstub * 16;
                                nstub += 1;
                                mem[so..so + 6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
                                mem[so + 6..so + 14].copy_from_slice(&(s as u64).to_le_bytes());
                                stub[si] = base + so;
                            }
                            t = stub[si] as i64;
                        }
                        put32(mem, t + add - p, "PC32")?;
                    }
                    9 | 41 | 42 => {
                        if got[si] == 0 {
                            let go = got_at + ngot * 8;
                            ngot += 1;
                            mem[go..go + 8].copy_from_slice(&(s as u64).to_le_bytes());
                            got[si] = base + go;
                        }
                        put32(mem, got[si] as i64 + add - p, "GOTPCREL")?;
                    }
                    10 => {
                        let v = (s as i64).wrapping_add(add);
                        if !(0..=u32::MAX as i64).contains(&v) {
                            return Err(format!("elf: R_X86_64_32 overflow for {}", sym.name));
                        }
                        mem[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
                    }
                    11 => put32(mem, (s as i64).wrapping_add(add), "32S")?,
                    _ => return Err(format!("elf: unsupported relocation type {ty} ({})", sym.name)),
                }
            }
        }
        if !missing.is_empty() {
            missing.sort();
            missing.dedup();
            return Err(format!("runtime does not provide: {}", missing.join(", ")));
        }
        let mut out = HashMap::new();
        let mut funcs = vec![];
        let mut pm = vec![];
        for (i, s) in syms.iter().enumerate() {
            if s.shndx != 0 && s.shndx < 0xff00 && !s.name.is_empty() && (s.ty == 1 || s.ty == 2 || s.ty == 0) && addr[i] != 0 {
                out.insert(s.name.clone(), addr[i]);
                if s.ty == 2 {
                    funcs.push((addr[i], s.name.clone()));
                    pm.push(s.size);
                }
            }
        }
        Ok(Linked { syms: out, funcs, fsizes: pm, bytes: total, base })
    })();
    let linked = match res {
        Ok(l) => l,
        Err(e) => {
            unsafe { munmap(base as *mut c_void, total) };
            return Err(e);
        }
    };
    unsafe {
        if ro_at > 0 && mprotect(base as *mut c_void, ro_at, 5) != 0 {
            return Err("jit: mprotect failed".into());
        }
        if rw_at > ro_at {
            mprotect((base + ro_at) as *mut c_void, rw_at - ro_at, 1);
        }
        if let Some(i) = eh {
            register_frame(base + off[i]);
        }
    }
    Ok(linked)
}

/// `__register_frame` (libgcc / libunwind), looked up once.
unsafe fn register_frame(p: usize) {
    static F: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let f = *F.get_or_init(|| {
        let n = CString::new("__register_frame").unwrap();
        dlsym(std::ptr::null_mut(), n.as_ptr()) as usize
    });
    if f != 0 {
        let f: unsafe extern "C" fn(*const u8) = std::mem::transmute(f);
        f(p as *const u8);
    }
}

#[cfg(test)]
mod tests {
    extern "C" fn ext(x: i64) -> i64 {
        x * 10
    }

    /// The compile server's object path + this linker: far external call
    /// (stub), writable global, read-only table of pointers (R_X86_64_64),
    /// libm via the process symbol table.
    #[test]
    fn link_and_call() {
        let ir = r#"
@counter = global i64 5
@tab = constant [2 x ptr] [ptr @g, ptr @ext]
declare i64 @ext(i64)
declare double @fmod(double, double)
define i64 @g(i64 %x) { %r = add i64 %x, 1
  ret i64 %r }
define i64 @f(i64 %x) {
  %p = getelementptr [2 x ptr], ptr @tab, i64 0, i64 1
  %e = load ptr, ptr %p
  %a = call i64 %e(i64 %x)
  %b = call i64 @ext(i64 %a)
  %c = load i64, ptr @counter
  %c1 = add i64 %c, 1
  store i64 %c1, ptr @counter
  %d = add i64 %b, %c1
  %fx = sitofp i64 %x to double
  %m = call double @fmod(double %fx, double 4.0)
  %mi = fptosi double %m to i64
  %r = add i64 %d, %mi
  ret i64 %r
}"#;
        use inkwell::targets::{CodeModel, RelocMode};
        // (None = the server's path: MCJIT's target machine)
        for v in [None, Some((RelocMode::Static, CodeModel::Large)), Some((RelocMode::PIC, CodeModel::Default))] {
            let (rm, cm) = v.unwrap_or((RelocMode::Static, CodeModel::Large));
            let tm = crate::machine_cm(2, rm, cm).unwrap();
            let ctx = inkwell::context::Context::create();
            let m = crate::parse_opt(&ctx, ir, &tm, 2, false).unwrap();
            let obj = match v {
                None => unsafe { crate::oop_server::emit_mcjit(m.as_mut_ptr(), 2) }.unwrap(),
                Some(_) => tm.write_to_memory_buffer(&m, inkwell::targets::FileType::Object).unwrap().as_slice().to_vec(),
            };
            let l = super::link(&obj, &|n| if n == "ext" { Some(ext as usize) } else { super::process_sym(n) }).unwrap();
            let f: extern "C" fn(i64) -> i64 = unsafe { std::mem::transmute(l.syms["f"]) };
            // 7 -> ext 70 -> ext 700, + counter 6, + fmod(7,4)=3
            assert_eq!(f(7), 709);
            assert_eq!(f(7), 710);
            assert!(l.funcs.iter().any(|(_, n)| n == "g"));
        }
    }
}

/// Process-wide symbol lookup (`dlsym(RTLD_DEFAULT)`), the last resort for
/// undefined symbols (libc/libm functions LLVM calls, as MCJIT does).
pub fn process_sym(name: &str) -> Option<usize> {
    let n = CString::new(name).ok()?;
    let p = unsafe { dlsym(std::ptr::null_mut(), n.as_ptr()) };
    (!p.is_null()).then_some(p as usize)
}
