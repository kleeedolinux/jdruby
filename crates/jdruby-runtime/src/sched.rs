//! Green threads on coroutines (first step towards real threads).
//!
//! Every Ruby Thread other than the main one is a coroutine (`fiber.rs`)
//! registered here. They run on the one OS thread that owns the VM, so
//! `main_thread()` and every runtime structure stay single-threaded (the
//! "global VM lock" is implicit). A thread runs until it blocks: the
//! blocking primitives (`sched_wait`, `sched_join`, `sched_pass`,
//! `sched_sleep`) switch to the other runnable threads. The main thread
//! drives the others whenever it blocks; at exit the others are abandoned
//! (CRuby kills them). There is no preemption yet: a thread that never
//! blocks starves the others.
//!
//! Exceptions raised in a thread end it; they are kept and re-raised by
//! `sched_join` (Thread#join/value).
//!
//! API for core (`Thread`, `Mutex`, `Queue`, `ConditionVariable`):
//! [`sched_spawn`], [`sched_join`], [`sched_wait`], [`sched_pass`],
//! [`sched_sleep`], [`sched_current`], [`sched_alive`], [`sched_status`],
//! [`sched_locals`]. Mutex/Queue/CV are plain Ruby-side state plus
//! `sched_wait(th, || condition, deadline)`. [`sched_interrupt`] delivers
//! `Thread#raise`/`Thread#kill` to a thread blocked in any of them, and
//! [`sched_wait_fd`] waits for a file descriptor: when every thread is
//! blocked the driver sleeps in `poll(2)` on all waited fds with the nearest
//! deadline as timeout (no busy polling).
use crate::*;
use std::time::{Duration, Instant};

struct GThread {
    ctx: Value,
    /// Exception that ended the thread (or nil).
    exc: Value,
    /// Final value of the body.
    value: Value,
    done: bool,
    /// Pending interruption (`sched_interrupt`), nil if none.
    interrupt: Value,
    /// Deadline of the wait this thread is blocked in, if any.
    deadline: Option<Instant>,
}

static mut THREADS: Vec<GThread> = Vec::new();
static mut ROOT_LOCALS: Value = Value::NIL;
/// Set when some thread got past a wait or finished during a round.
static mut PROGRESS: bool = false;
/// Set when a thread that yielded without progress waits with a deadline.
static mut TIMED: bool = false;
/// Interruption pending for the main thread (ctx nil).
static mut MAIN_INTERRUPT: Value = Value::NIL;
/// File descriptors waited on by blocked threads: (fd, events, waiters).
static mut FD_WAITS: Vec<(i32, i16, u32)> = Vec::new();
static ONCE: std::sync::Once = std::sync::Once::new();

unsafe fn roots(v: &mut jdruby_gc::Visitor) {
    for t in (*(&raw const THREADS)).iter() {
        v.visit_value(t.ctx);
        v.visit_value(t.exc);
        v.visit_value(t.value);
        v.visit_value(t.interrupt);
    }
    v.visit_value(ROOT_LOCALS);
    v.visit_value(MAIN_INTERRUPT);
}
fn threads() -> &'static mut Vec<GThread> {
    unsafe { &mut *(&raw mut THREADS) }
}
fn find(ctx: Value) -> Option<&'static mut GThread> {
    threads().iter_mut().find(|t| t.ctx == ctx)
}
/// Is the running coroutine a green thread (vs. the main thread or a Fiber)?
fn current_thread() -> Option<Value> {
    let c = coro_current();
    if c.is_nil() { None } else { find(c).map(|t| t.ctx) }
}

/// Start a thread running `f(th, data, NIL)`; returns its context (a
/// Kind::Fiber object of class `class`; keep it in the Thread object). It
/// first runs when the current thread blocks.
pub fn sched_spawn(class: Value, f: CoroFn, data: Value) -> Value {
    ONCE.call_once(|| jdruby_gc::add_root_provider(roots));
    let ctx = coro_new(class, f, data);
    threads().push(GThread { ctx, exc: Value::NIL, value: Value::NIL, done: false, interrupt: Value::NIL, deadline: None });
    ctx
}
/// Context of the running thread (nil = main thread).
pub fn sched_current() -> Value {
    current_thread().unwrap_or(Value::NIL)
}
pub fn sched_alive(ctx: Value) -> bool {
    find(ctx).is_some_and(|t| !t.done)
}
/// "run" (running now), "sleep" (blocked or not started), false (finished
/// normally), nil (ended by an exception) — Thread#status.
pub fn sched_status(ctx: Value) -> Value {
    match find(ctx) {
        Some(t) if t.done => if t.exc.is_nil() { Value::FALSE } else { Value::NIL },
        Some(t) if Some(t.ctx) == current_thread() => str_from("run"),
        Some(_) => str_from("sleep"),
        None => Value::FALSE,
    }
}
/// Thread-local storage slot (a Value the caller manages, e.g. a Hash) of
/// `ctx` (nil = main thread).
pub fn sched_locals(ctx: Value) -> &'static mut Value {
    if ctx.is_nil() {
        return unsafe { &mut *(&raw mut ROOT_LOCALS) };
    }
    match coro_payload(ctx) {
        Some(c) => &mut c.locals,
        None => unsafe { &mut *(&raw mut ROOT_LOCALS) },
    }
}

/// Interrupt thread `ctx` (nil = main thread): its current or next blocking
/// call (`sched_wait` and everything built on it, `sched_pass`,
/// `sched_sleep`, `sched_join`, `sched_wait_fd`) returns `Err` with `exc` as
/// the pending value. `exc` is an exception object (Thread#raise) or any
/// other pending value the caller unwinds with (e.g. a throw tag for
/// Thread#kill, so `ensure` blocks run). A later interrupt replaces an
/// undelivered one. Returns false if the thread has finished.
pub fn sched_interrupt(ctx: Value, exc: Value) -> bool {
    if ctx.is_nil() {
        // PROGRESS too: the main thread may be in sched_wait's round, and an undelivered
        // interrupt is not a deadlock (timeout gem 0.6.1: tests/gems/repro/timeout_gem_queue_pop.rb)
        unsafe {
            MAIN_INTERRUPT = exc;
            PROGRESS = true;
        }
        return true;
    }
    match find(ctx) {
        Some(t) if !t.done => {
            t.interrupt = exc;
            unsafe { PROGRESS = true };
            true
        }
        _ => false,
    }
}
/// Take the running thread's pending interruption, as an `Err`.
fn check_interrupt(th: &mut Thread) -> R<()> {
    let slot: &mut Value = match current_thread() {
        Some(ctx) => &mut find(ctx).unwrap().interrupt,
        None if coro_current().is_nil() => unsafe { &mut *(&raw mut MAIN_INTERRUPT) },
        None => return Ok(()),
    };
    if slot.is_nil() {
        return Ok(());
    }
    let e = std::mem::replace(slot, Value::NIL);
    if e.is_heap() && kind_of_heap(e) != Kind::Internal as u8 {
        return Err(raise_value(th, e));
    }
    th.head.pending = e;
    Err(Exc)
}

/// Resume one thread from the driver; records its end.
fn run_one(th: &mut Thread, i: usize) {
    let ctx = threads()[i].ctx;
    if coro_state(ctx) == Some(CoroState::Created) {
        unsafe { PROGRESS = true };
    }
    let r = coro_resume(th, ctx, Value::NIL);
    if !coro_alive(ctx) {
        let t = find(ctx).unwrap();
        t.done = true;
        unsafe { PROGRESS = true };
        match r {
            Ok(v) => t.value = v,
            Err(_) => {
                t.exc = th.head.pending;
                th.head.pending = Value::NIL;
            }
        }
    } else if r.is_err() {
        th.head.pending = Value::NIL;
    }
}

/// Block the running thread until `ready()` holds (or `deadline` passes:
/// returns Ok(false)). Other threads run meanwhile. If nothing can make
/// progress, raises the CRuby deadlock `fatal`.
pub fn sched_wait(th: &mut Thread, ready: &mut dyn FnMut() -> bool, deadline: Option<Instant>) -> R<bool> {
    loop {
        check_interrupt(th)?;
        if ready() {
            return Ok(true);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(false);
        }
        if current_thread().is_some() {
            // a green thread: hand control back to the driver
            if deadline.is_some() {
                unsafe { TIMED = true };
            }
            if let Some(t) = current_thread().and_then(find) {
                t.deadline = deadline;
            }
            let r = coro_yield(th, Value::NIL);
            if let Some(t) = current_thread().and_then(find) {
                t.deadline = None;
            }
            r?;
            check_interrupt(th)?;
            if ready() {
                unsafe { PROGRESS = true };
                return Ok(true);
            }
            continue;
        }
        // the main thread (or a Fiber on it) drives one round
        unsafe {
            PROGRESS = false;
            TIMED = false;
        }
        let n = threads().len();
        let mut ran = false;
        for i in 0..n {
            if i < threads().len() && !threads()[i].done && coro_state(threads()[i].ctx) != Some(CoroState::Running) {
                let ctx = threads()[i].ctx;
                // skip threads in the current resumer chain
                if coro_state(ctx) == Some(CoroState::Suspended) || coro_state(ctx) == Some(CoroState::Created) {
                    ran = true;
                    run_one(th, i);
                }
            }
            if ready() {
                return Ok(true);
            }
        }
        if !ran || unsafe { !PROGRESS } {
            if ready() {
                return Ok(true);
            }
            let fds = unsafe { !(*(&raw const FD_WAITS)).is_empty() };
            if deadline.is_some() || unsafe { TIMED } || fds {
                // everyone is blocked: sleep until the nearest deadline or
                // until a waited fd becomes ready
                let next = threads().iter().filter(|t| !t.done).filter_map(|t| t.deadline).chain(deadline).min();
                let d = next.map(|dl| dl.saturating_duration_since(Instant::now()));
                jdruby_gc::blocking_enter(th.head_ptr());
                idle_wait(d);
                jdruby_gc::blocking_leave(th.head_ptr());
                continue;
            }
            // nobody can move: every thread waits on something only a
            // blocked thread could provide
            return Err(deadlock(th));
        }
    }
}
#[cfg(unix)]
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
#[cfg(unix)]
extern "C" {
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
}
/// Block the OS thread until a waited fd is ready or `d` passed (None = no
/// deadline: only an fd can end the wait).
fn idle_wait(d: Option<Duration>) {
    let waits: Vec<(i32, i16)> = unsafe { (*(&raw const FD_WAITS)).iter().map(|&(f, e, _)| (f, e)).collect() };
    #[cfg(unix)]
    if !waits.is_empty() {
        let mut p: Vec<PollFd> = waits.iter().map(|&(fd, events)| PollFd { fd, events, revents: 0 }).collect();
        // Round up (waking before the deadline would spin once more); cap at
        // 10 ms because waits that poll an fd inside their `ready` closure
        // (not registered here) are only re-checked when we wake up.
        let ms = d.map_or(10, |d| d.as_micros().div_ceil(1000).min(10) as i32);
        unsafe { poll(p.as_mut_ptr(), p.len() as u64, ms) };
        return;
    }
    let _ = waits;
    // Nothing registered: `ready` closures may wait on external events
    // (fds polled inside them), so keep the old 1 ms re-check interval.
    std::thread::sleep(d.map_or(Duration::from_millis(1), |d| d.min(Duration::from_millis(1))));
}

/// Wait until `fd` has one of `events` (poll(2) bits) or `deadline` passes
/// (Ok(0)); other threads run meanwhile, and while every thread is blocked
/// the OS thread sleeps in poll(2). Interruptible like `sched_wait`.
pub fn sched_wait_fd(th: &mut Thread, fd: i32, events: i16, deadline: Option<Instant>) -> R<i16> {
    let mut rev = poll_now(fd, events);
    if rev != 0 {
        return Ok(rev);
    }
    let w = unsafe { &mut *(&raw mut FD_WAITS) };
    match w.iter_mut().find(|e| e.0 == fd && e.1 == events) {
        Some(e) => e.2 += 1,
        None => w.push((fd, events, 1)),
    }
    let r = sched_wait(th, &mut || {
        rev = poll_now(fd, events);
        rev != 0
    }, deadline);
    let w = unsafe { &mut *(&raw mut FD_WAITS) };
    if let Some(i) = w.iter().position(|e| e.0 == fd && e.1 == events) {
        w[i].2 -= 1;
        if w[i].2 == 0 {
            w.swap_remove(i);
        }
    }
    r?;
    Ok(rev)
}
fn poll_now(fd: i32, events: i16) -> i16 {
    #[cfg(unix)]
    {
        let mut p = PollFd { fd, events, revents: 0 };
        if unsafe { poll(&mut p, 1, 0) } > 0 {
            return if p.revents == 0 { events } else { p.revents };
        }
        0
    }
    #[cfg(not(unix))]
    {
        let _ = (fd, events);
        events
    }
}

fn deadlock(th: &mut Thread) -> Exc {
    let cls = const_get_own(vm().c.object, intern("fatal")).filter(|v| v.is_heap()).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(cls, "No live threads left. Deadlock?"))
}

/// Thread#join / #value: wait for `ctx` to finish; returns its value or
/// re-raises the exception that ended it. `deadline` = join(timeout):
/// Ok(None) when it expired.
pub fn sched_join(th: &mut Thread, ctx: Value, deadline: Option<Instant>) -> R<Option<Value>> {
    if Some(ctx) == current_thread() {
        return Err(th.raise(vm().c.runtime_error, "Target thread must not be current thread"));
    }
    let ok = sched_wait(th, &mut || find(ctx).is_none_or(|t| t.done), deadline)?;
    if !ok {
        return Ok(None);
    }
    match find(ctx) {
        Some(t) if !t.exc.is_nil() => {
            let e = t.exc;
            Err(raise_value(th, e))
        }
        Some(t) => Ok(Some(t.value)),
        None => Ok(Some(Value::NIL)),
    }
}
/// Thread.pass: let every other runnable thread run once.
pub fn sched_pass(th: &mut Thread) -> R<()> {
    if current_thread().is_some() {
        // a voluntary switch: this thread is doing work
        unsafe { PROGRESS = true };
        coro_yield(th, Value::NIL)?;
        return check_interrupt(th);
    }
    for i in 0..threads().len() {
        if i < threads().len() && !threads()[i].done && matches!(coro_state(threads()[i].ctx), Some(CoroState::Suspended | CoroState::Created)) {
            run_one(th, i);
        }
    }
    Ok(())
}
/// Kernel#sleep inside threads: other threads run while this one sleeps.
pub fn sched_sleep(th: &mut Thread, d: Duration) -> R<()> {
    let end = Instant::now() + d;
    if threads().iter().all(|t| t.done) && current_thread().is_none() {
        jdruby_gc::blocking_enter(th.head_ptr());
        std::thread::sleep(d);
        jdruby_gc::blocking_leave(th.head_ptr());
        return Ok(());
    }
    sched_wait(th, &mut || Instant::now() >= end, Some(end))?;
    Ok(())
}
