//! Built-in sampling profiler (`JDRUBY_PROF=1`): SIGPROF every 250 us of CPU
//! time records the interrupted instruction pointer; at exit the samples are
//! attributed to JIT-compiled functions (addresses from the JIT) or to
//! native symbols (`nm` on the executable) and printed to stderr. Exists
//! because `perf` is unavailable on the build box. Linux x86-64 only.

use std::sync::atomic::{AtomicUsize, Ordering};

const N: usize = 1 << 21;
static mut SAMPLES: [u64; N] = [0; N];
static COUNT: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct SigAction {
    handler: usize,
    mask: [u64; 16],
    flags: i32,
    restorer: usize,
}
#[repr(C)]
struct Timeval {
    sec: i64,
    usec: i64,
}
#[repr(C)]
struct Itimerval {
    interval: Timeval,
    value: Timeval,
}
extern "C" {
    fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
    fn setitimer(which: i32, new: *const Itimerval, old: *mut Itimerval) -> i32;
}
const SIGPROF: i32 = 27;
const ITIMER_PROF: i32 = 2;
const SA_SIGINFO: i32 = 4;
const SA_RESTART: i32 = 0x1000_0000;

extern "C" fn on_prof(_sig: i32, _info: *mut u8, uc: *mut u8) {
    // ucontext_t: uc_flags, uc_link, uc_stack (24 bytes), then
    // mcontext gregs; REG_RIP = 16.
    let rip = unsafe { *(uc.add(40 + 16 * 8) as *const u64) };
    let i = COUNT.fetch_add(1, Ordering::Relaxed);
    if i < N {
        unsafe { *std::ptr::addr_of_mut!(SAMPLES[i]) = rip };
    }
}

pub fn enabled() -> bool {
    std::env::var_os("JDRUBY_PROF").is_some()
}

pub fn start() {
    unsafe {
        let act = SigAction { handler: on_prof as *const () as usize, mask: [0; 16], flags: SA_SIGINFO | SA_RESTART, restorer: 0 };
        sigaction(SIGPROF, &act, std::ptr::null_mut());
        let t = Timeval { sec: 0, usec: 250 };
        let it = Itimerval { interval: Timeval { sec: 0, usec: 250 }, value: t };
        setitimer(ITIMER_PROF, &it, std::ptr::null_mut());
    }
}

/// Stops sampling and prints the top entries.
pub fn report(jit_syms: &[(usize, String)]) {
    unsafe {
        let it = Itimerval { interval: Timeval { sec: 0, usec: 0 }, value: Timeval { sec: 0, usec: 0 } };
        setitimer(ITIMER_PROF, &it, std::ptr::null_mut());
    }
    let n = COUNT.load(Ordering::Relaxed).min(N);
    let samples: Vec<u64> = (0..n).map(|i| unsafe { *std::ptr::addr_of!(SAMPLES[i]) }).collect();
    // native symbols: nm on the executable plus its load base
    let mut syms: Vec<(u64, String)> = jit_syms.iter().map(|(a, s)| (*a as u64, format!("[jit] {s}"))).collect();
    let exe = std::fs::read_link("/proc/self/exe").unwrap_or_default();
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let mut base = 0u64;
    for l in maps.lines() {
        if l.ends_with(exe.to_string_lossy().as_ref()) {
            let a = l.split('-').next().unwrap_or("0");
            let off = l.split_whitespace().nth(2).unwrap_or("0");
            if u64::from_str_radix(off, 16).unwrap_or(1) == 0 {
                base = u64::from_str_radix(a, 16).unwrap_or(0);
                break;
            }
        }
    }
    if let Ok(o) = std::process::Command::new("nm").args(["-C", "--defined-only"]).arg(&exe).output() {
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            let mut it = l.splitn(3, ' ');
            if let (Some(a), Some(k), Some(name)) = (it.next(), it.next(), it.next()) {
                if k == "t" || k == "T" || k == "W" || k == "w" {
                    if let Ok(a) = u64::from_str_radix(a, 16) {
                        syms.push((a + base, name.to_string()));
                    }
                }
            }
        }
    }
    // shared libraries (libLLVM, libc): dynamic symbols at their load base
    // (first mapping, offset 0), "[lib] name" when the symbol is unknown
    let mut seen = std::collections::HashSet::new();
    for l in maps.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 6 || !f[5].contains(".so") || f[2].trim_start_matches('0') != "" || !seen.insert(f[5]) {
            continue;
        }
        let Ok(lb) = u64::from_str_radix(f[0].split('-').next().unwrap_or("0"), 16) else { continue };
        let lib = f[5].rsplit('/').next().unwrap_or(f[5]);
        syms.push((lb, format!("[{lib}] ?")));
        if let Ok(o) = std::process::Command::new("nm").args(["-D", "-C", "--defined-only"]).arg(f[5]).output() {
            for l in String::from_utf8_lossy(&o.stdout).lines() {
                let mut it = l.splitn(3, ' ');
                if let (Some(a), Some(k), Some(name)) = (it.next(), it.next(), it.next()) {
                    if k == "t" || k == "T" || k == "W" || k == "w" {
                        if let Ok(a) = u64::from_str_radix(a, 16) {
                            syms.push((a + lb, format!("[{lib}] {name}")));
                        }
                    }
                }
            }
        }
    }
    syms.sort_by_key(|s| s.0);
    let mut counts: std::collections::HashMap<&str, usize> = Default::default();
    for &s in &samples {
        let i = syms.partition_point(|x| x.0 <= s);
        let name = if i == 0 { "?" } else { syms[i - 1].1.as_str() };
        *counts.entry(name).or_default() += 1;
    }
    // JDRUBY_PROF=<path>: also write the hottest JIT function's code to
    // <path>.bin and its sample offsets to <path>.txt (objdump -D -b binary).
    if let Some(path) = std::env::var_os("JDRUBY_PROF").filter(|p| p.len() > 1) {
        let path = path.to_string_lossy().into_owned();
        let hot = counts.iter().filter(|(k, _)| k.starts_with("[jit]")).max_by_key(|(_, c)| **c).map(|(k, _)| *k);
        if let Some(h) = hot {
            if let Some(i) = syms.iter().position(|s| s.1 == h) {
                let start = syms[i].0;
                let end = syms.get(i + 1).map(|s| s.0).unwrap_or(start + 4096).min(start + (4 << 20));
                let code = unsafe { std::slice::from_raw_parts(start as *const u8, (end - start) as usize) };
                let _ = std::fs::write(format!("{path}.bin"), code);
                let mut offs: std::collections::BTreeMap<u64, usize> = Default::default();
                for &s in &samples {
                    if s >= start && s < end {
                        *offs.entry(s - start).or_default() += 1;
                    }
                }
                let mut v: Vec<_> = offs.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                let txt: String = v.iter().map(|(o, c)| format!("{o:x} {c}\n")).collect();
                let _ = std::fs::write(format!("{path}.txt"), txt);
            }
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("jdruby profile: {n} samples");
    for (name, c) in v.iter().take(40) {
        eprintln!("{:6.2}% {:7} {}", *c as f64 * 100.0 / n.max(1) as f64, c, name);
    }
}
