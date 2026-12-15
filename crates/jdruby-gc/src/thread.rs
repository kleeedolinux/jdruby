//! Mutator threads, thread-local allocation buffers and stop-the-world.
//!
//! Invariants:
//! * Every thread that allocates or holds heap references is registered; its
//!   `ThreadRec` is reachable from the `CUR` TLS slot and from `THREADS`.
//! * A thread's state is changed only under the `THREADS` lock. Before a
//!   thread leaves `RUNNING` it records its stack pointer and callee-saved
//!   registers (`capture`), so the collector can scan `[sp, stack_base)` and
//!   `regs` conservatively while the thread is stopped.
//! * `REQUESTED` is set only by the holder of the heap lock, while it holds
//!   the `THREADS` lock; it is cleared before the heap lock is released.
//! * A thread that cannot take the heap lock immediately counts as BLOCKING
//!   while it waits, so a collector holding the heap lock never waits on it.
//! * The collector owns every `Tlab` while the world is stopped.

use crate::lock;
use jdruby_abi::{Header, ThreadHead};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Bit of `ThreadHead::interrupt` set by JDGC when it requests a safepoint.
pub const INTERRUPT_GC: u64 = 1 << 0;

pub const RUNNING: u8 = 0;
pub const PARKED: u8 = 1;
pub const BLOCKING: u8 = 2;
pub const NREGS: usize = 16;

#[repr(C)]
#[derive(Default)]
pub struct Tlab {
    pub cursor: usize,
    pub limit: usize,
    pub count: u64,
    pub block: usize,
    pub next_line: usize,
    pub hole_start: usize,
    pub ov_cursor: usize,
    pub ov_limit: usize,
    pub ov_start: usize,
    /// End bits are recorded lazily (`heap::close_tlab`): objects in
    /// `[recorded, cursor)` and `[ov_recorded, ov_cursor)` have start bits
    /// but no end bits yet.
    pub recorded: usize,
    pub ov_recorded: usize,
}

#[repr(C)]
pub struct ThreadRec {
    pub tlab: Tlab,
    pub th: *mut ThreadHead,
    pub stack_base: usize,
    pub sp: usize,
    pub regs: [u64; NREGS],
    pub state: AtomicU8,
    pub remset: Vec<*mut Header>,
}

pub struct Threads {
    pub list: Vec<*mut ThreadRec>,
}
unsafe impl Send for Threads {}

pub static THREADS: Mutex<Threads> = Mutex::new(Threads { list: Vec::new() });
pub static CV: Condvar = Condvar::new();
pub static REQUESTED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CUR: Cell<*mut ThreadRec> = const { Cell::new(core::ptr::null_mut()) };
}

#[inline(always)]
pub fn current() -> *mut ThreadRec {
    CUR.with(|c| c.get())
}

/// Spill callee-saved registers into `regs` and return the stack pointer.
/// Anything the callers keep in registers is now in `regs` or in a stack slot
/// at or above the returned address.
#[inline(never)]
pub unsafe fn capture(regs: *mut [u64; NREGS]) -> usize {
    let sp: usize;
    #[cfg(target_arch = "x86_64")]
    core::arch::asm!(
        "mov [{r}], rbx", "mov [{r} + 8], rbp", "mov [{r} + 16], r12", "mov [{r} + 24], r13",
        "mov [{r} + 32], r14", "mov [{r} + 40], r15", "mov [{r} + 48], rdi", "mov [{r} + 56], rsi",
        "mov {sp}, rsp",
        r = in(reg) regs as *mut u64, sp = out(reg) sp, options(nostack, preserves_flags));
    #[cfg(target_arch = "aarch64")]
    core::arch::asm!(
        "stp x19, x20, [{r}]", "stp x21, x22, [{r}, #16]", "stp x23, x24, [{r}, #32]",
        "stp x25, x26, [{r}, #48]", "stp x27, x28, [{r}, #64]", "str x29, [{r}, #80]",
        "mov {sp}, sp",
        r = in(reg) regs as *mut u64, sp = out(reg) sp, options(nostack, preserves_flags));
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    compile_error!("JDGC: add register capture for this architecture");
    sp
}

fn set_state(g: &MutexGuard<'_, Threads>, rec: *mut ThreadRec, s: u8) {
    let _ = g;
    unsafe { (*rec).state.store(s, Ordering::Release) }
}

/// Stop here until the pending collection finishes.
#[inline(never)]
pub unsafe fn park(rec: *mut ThreadRec) {
    (*rec).sp = capture(&mut (*rec).regs);
    let mut g = lock(&THREADS);
    set_state(&g, rec, PARKED);
    CV.notify_all();
    while REQUESTED.load(Ordering::Acquire) {
        g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    set_state(&g, rec, RUNNING);
}

#[inline(never)]
pub unsafe fn enter_blocking(rec: *mut ThreadRec) {
    (*rec).sp = capture(&mut (*rec).regs);
    let g = lock(&THREADS);
    set_state(&g, rec, BLOCKING);
    CV.notify_all();
}

pub unsafe fn leave_blocking(rec: *mut ThreadRec) {
    let mut g = lock(&THREADS);
    while REQUESTED.load(Ordering::Acquire) {
        g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    set_state(&g, rec, RUNNING);
}

unsafe fn interrupt_word(th: *mut ThreadHead) -> &'static AtomicU64 {
    AtomicU64::from_ptr(&mut (*th).interrupt)
}

/// Called with the heap lock held. Returns with every other thread stopped.
pub unsafe fn stop_world(me: *mut ThreadRec) -> MutexGuard<'static, Threads> {
    let mut g = lock(&THREADS);
    REQUESTED.store(true, Ordering::SeqCst);
    for &r in g.list.iter() {
        if r != me && !(*r).th.is_null() {
            interrupt_word((*r).th).fetch_or(INTERRUPT_GC, Ordering::SeqCst);
        }
    }
    loop {
        let all = g.list.iter().all(|&r| r == me || (*r).state.load(Ordering::Acquire) != RUNNING);
        if all {
            return g;
        }
        g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
}

pub unsafe fn resume_world(g: MutexGuard<'static, Threads>) {
    for &r in g.list.iter() {
        if !(*r).th.is_null() {
            interrupt_word((*r).th).fetch_and(!INTERRUPT_GC, Ordering::SeqCst);
        }
    }
    REQUESTED.store(false, Ordering::SeqCst);
    CV.notify_all();
    drop(g);
}

pub unsafe fn register(th: *mut ThreadHead, stack_base: usize) {
    let cur = current();
    if !cur.is_null() {
        (*cur).th = th;
        (*cur).stack_base = stack_base;
        return;
    }
    let rec = Box::into_raw(Box::new(ThreadRec {
        tlab: Tlab::default(),
        th,
        stack_base,
        sp: stack_base,
        regs: [0; NREGS],
        state: AtomicU8::new(RUNNING),
        remset: Vec::new(),
    }));
    let mut g = lock(&THREADS);
    while REQUESTED.load(Ordering::Acquire) {
        g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    g.list.push(rec);
    drop(g);
    CUR.with(|c| c.set(rec));
}

/// Remove the current thread. `flush` receives the record (under the THREADS
/// lock, world running) to hand over remembered objects and counters.
pub unsafe fn unregister(flush: impl Fn(*mut ThreadRec)) {
    let rec = current();
    if rec.is_null() {
        return;
    }
    loop {
        let mut g = lock(&THREADS);
        if !REQUESTED.load(Ordering::Acquire) {
            g.list.retain(|&r| r != rec);
            flush(rec);
            break;
        }
        drop(g);
        park(rec);
    }
    CUR.with(|c| c.set(core::ptr::null_mut()));
    drop(Box::from_raw(rec));
}
