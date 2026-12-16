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
    /// Parked in `sched_wait` (Thread#status "sleep"); a thread that only
    /// yielded in Thread.pass or has not started yet is runnable ("run").
    blocked: bool,
    /// Thread#name for the OS (prctl PR_SET_NAME, at most 15 bytes + NUL); empty = unnamed.
    os_name: [u8; 16],
}

/// Thread#name= : the VM's OS thread carries the running Ruby thread's name while that
/// thread runs (CRuby names each native thread; with green threads the one OS thread
/// takes the name of whoever runs: /proc/self/task/*/comm, puma test_thread_name_linux).
static mut MAIN_OS_NAME: [u8; 16] = [0; 16];
static mut CUR_OS_NAME: [u8; 16] = [0; 16];
pub fn sched_set_os_name(ctx: Value, name: &[u8]) {
    let mut n = [0u8; 16];
    let k = name.len().min(15);
    n[..k].copy_from_slice(&name[..k]);
    if ctx.is_nil() {
        unsafe { MAIN_OS_NAME = n };
    } else if let Some(t) = find(ctx) {
        t.os_name = n;
    }
    if (ctx.is_nil() && current_thread().is_none()) || Some(ctx) == current_thread() {
        apply_os_name(n);
    }
}
fn apply_os_name(n: [u8; 16]) {
    #[cfg(target_os = "linux")]
    unsafe {
        if n == CUR_OS_NAME {
            return;
        }
        if CUR_OS_NAME == [0; 16] && MAIN_OS_NAME == [0; 16] && n == [0; 16] {
            return;
        }
        extern "C" {
            fn prctl(op: i32, a: u64, b: u64, c: u64, d: u64) -> i32;
        }
        let mut want = n;
        if want == [0; 16] {
            // unnamed: back to the program name (/proc/self/comm at the first rename)
            want = ORIG_OS_NAME.get_or_init(|| {
                let mut o = [0u8; 16];
                prctl(16 /* PR_GET_NAME */, o.as_mut_ptr() as u64, 0, 0, 0);
                o
            }).to_owned();
        } else {
            ORIG_OS_NAME.get_or_init(|| {
                let mut o = [0u8; 16];
                prctl(16, o.as_mut_ptr() as u64, 0, 0, 0);
                o
            });
        }
        prctl(15 /* PR_SET_NAME */, want.as_ptr() as u64, 0, 0, 0);
        CUR_OS_NAME = n;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = n;
}
static ORIG_OS_NAME: std::sync::OnceLock<[u8; 16]> = std::sync::OnceLock::new();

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

/// The green thread the running code belongs to: the current coroutine itself, or
/// (a Fiber running inside a thread) the thread in its resumer chain. None = main.
fn owner_thread() -> Option<Value> {
    if let Some(t) = current_thread() {
        return Some(t);
    }
    if coro_current().is_nil() {
        return None;
    }
    threads().iter().find(|t| !t.done && coro_in_chain(t.ctx)).map(|t| t.ctx)
}

/// Start a thread running `f(th, data, NIL)`; returns its context (a
/// Kind::Fiber object of class `class`; keep it in the Thread object). It
/// first runs when the current thread blocks.
pub fn sched_spawn(class: Value, f: CoroFn, data: Value) -> Value {
    ONCE.call_once(|| jdruby_gc::add_root_provider(roots));
    let ctx = coro_new(class, f, data);
    threads().push(GThread { ctx, exc: Value::NIL, value: Value::NIL, done: false, interrupt: Value::NIL, deadline: None, blocked: false, os_name: [0; 16] });
    timer_start(main_thread());
    TIMER_ALIVE.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx
}
/// Context of the running thread (nil = main thread).
pub fn sched_current() -> Value {
    // a Fiber running inside a green thread belongs to that thread (Thread.current)
    owner_thread().unwrap_or(Value::NIL)
}
pub fn sched_alive(ctx: Value) -> bool {
    find(ctx).is_some_and(|t| !t.done)
}
/// "run" (running or runnable), "sleep" (blocked in a wait), false (finished
/// normally), nil (ended by an exception) — Thread#status.
pub fn sched_status(ctx: Value) -> Value {
    match find(ctx) {
        Some(t) if t.done => if t.exc.is_nil() { Value::FALSE } else { Value::NIL },
        Some(t) if Some(t.ctx) == current_thread() => str_from("run"),
        Some(t) if t.blocked => str_from("sleep"),
        Some(_) => str_from("run"),
        None => Value::FALSE,
    }
}
/// Call in the child right after fork(2): like CRuby only the forking thread
/// survives; every other green thread is finished (status false, value nil)
/// without unwinding, so its `ensure` never runs in the child.
pub fn sched_after_fork() {
    let cur = current_thread();
    for t in threads().iter_mut() {
        if Some(t.ctx) != cur && !t.done {
            t.done = true;
            t.exc = Value::NIL;
            t.value = Value::NIL;
            t.interrupt = Value::NIL;
            t.deadline = None;
            t.blocked = false;
        }
    }
    unsafe {
        if cur.is_none() {
            (*(&raw mut FD_WAITS)).clear();
        }
        MAIN_INTERRUPT = Value::NIL;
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
/// Signal.trap handlers run on the main thread (CRuby): the dispatcher queues the
/// signal number here and the main thread runs TRAP_HOOK at its next interrupt check.
static mut MAIN_TRAPS: Vec<i32> = Vec::new();
pub static mut TRAP_HOOK: Option<fn(&mut Thread, i32) -> R<()>> = None;
pub fn sched_queue_main_trap(sig: i32) {
    unsafe {
        (*(&raw mut MAIN_TRAPS)).push(sig);
        PROGRESS = true;
    }
}
/// Run the trap handlers queued for the main thread (no-op elsewhere).
pub fn sched_run_main_traps(th: &mut Thread) -> R<()> {
    if owner_thread().is_some() {
        return Ok(());
    }
    loop {
        let q = unsafe { &mut *(&raw mut MAIN_TRAPS) };
        if q.is_empty() {
            return Ok(());
        }
        let sig = q.remove(0);
        if let Some(h) = unsafe { TRAP_HOOK } {
            h(th, sig)?;
        }
    }
}
/// Take the running thread's pending interruption, as an `Err`.
fn check_interrupt(th: &mut Thread) -> R<()> {
    sched_run_main_traps(th)?;
    // a Fiber takes the interruptions of the thread it runs in (main or green)
    let slot: &mut Value = match owner_thread() {
        Some(ctx) => &mut find(ctx).unwrap().interrupt,
        None => unsafe { &mut *(&raw mut MAIN_INTERRUPT) },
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
    // while an autoload runs, a constant cache filled by one thread must not be hit by
    // another (the constant is only visible to the loading thread): every switch
    // invalidates the caches (ic_const, gconst, per-site) through the serial
    if crate::class::autoloads_active() {
        vm().const_serial += 1;
    }
    if coro_state(ctx) == Some(CoroState::Created) {
        unsafe { PROGRESS = true };
    }
    unsafe { SLICE_START = Some(Instant::now()) };
    let named = threads()[i].os_name != [0; 16] || unsafe { CUR_OS_NAME != [0; 16] };
    if named {
        apply_os_name(threads()[i].os_name);
    }
    let r = coro_resume(th, ctx, Value::NIL);
    if named || unsafe { CUR_OS_NAME != [0; 16] } {
        // back on the driver (main thread, or the thread that ran Thread.pass)
        let back = match current_thread() {
            Some(c) => find(c).map(|t| t.os_name).unwrap_or([0; 16]),
            None => unsafe { MAIN_OS_NAME },
        };
        apply_os_name(back);
    }
    if crate::class::autoloads_active() {
        vm().const_serial += 1;
    }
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
/// Set by core: a non-blocking Fiber under a Fiber scheduler waits by calling
/// scheduler.block(nil, timeout) (returns None when the running fiber has none).
pub static mut FIBER_BLOCK_HOOK: Option<fn(&mut Thread, Option<Instant>) -> Option<R<()>>> = None;

pub fn sched_wait(th: &mut Thread, ready: &mut dyn FnMut() -> bool, deadline: Option<Instant>) -> R<bool> {
    loop {
        check_interrupt(th)?;
        if ready() {
            return Ok(true);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(false);
        }
        if let Some(h) = unsafe { FIBER_BLOCK_HOOK } {
            if let Some(r) = h(th, deadline) {
                r?;
                continue;
            }
        }
        if let Some(owner) = owner_thread() {
            // a green thread (or a Fiber inside one): hand control back to the driver
            if deadline.is_some() {
                unsafe { TIMED = true };
            }
            if let Some(t) = find(owner) {
                t.deadline = deadline;
                t.blocked = true;
            }
            let r = if current_thread().is_some() { coro_yield(th, Value::NIL).map(|_| ()) } else { coro_park(th, owner) };
            if let Some(t) = find(owner) {
                t.deadline = None;
                t.blocked = false;
            }
            r?;
            check_interrupt(th)?;
            if ready() {
                unsafe { PROGRESS = true };
                return Ok(true);
            }
            continue;
        }
        // the main thread (or a Fiber on it) drives one round; meanwhile it is
        // blocked (Thread.main.status == "sleep" as seen by the other threads)
        let _blk = MainBlocked::enter();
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
                if (coro_state(ctx) == Some(CoroState::Suspended) || coro_state(ctx) == Some(CoroState::Created)) && !coro_in_chain(ctx) {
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
static mut MAIN_BLOCKED: u32 = 0;
struct MainBlocked;
impl MainBlocked {
    fn enter() -> MainBlocked {
        unsafe { MAIN_BLOCKED += 1 };
        MainBlocked
    }
}
impl Drop for MainBlocked {
    fn drop(&mut self) {
        unsafe { MAIN_BLOCKED -= 1 };
    }
}
/// Is the main thread blocked in a scheduler wait (its status "sleep")?
pub fn sched_main_blocked() -> bool {
    unsafe { MAIN_BLOCKED > 0 }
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
/// Set by core: a non-blocking Fiber under a Fiber scheduler waits for an fd through
/// scheduler.io_wait(io, events, timeout); returns the ready events (0 = timeout).
pub static mut FIBER_IO_HOOK: Option<fn(&mut Thread, i32, i16, Option<Instant>) -> Option<R<i16>>> = None;

pub fn sched_wait_fd(th: &mut Thread, fd: i32, events: i16, deadline: Option<Instant>) -> R<i16> {
    let mut rev = poll_now(fd, events);
    if rev != 0 {
        return Ok(rev);
    }
    if let Some(h) = unsafe { FIBER_IO_HOOK } {
        if let Some(r) = h(th, fd, events, deadline) {
            return r;
        }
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
            // abort_on_exception also queued this exception for the joiner (the main
            // thread): CRuby raises it once there; drop the queued copy (compat5:
            // activerecord connection_pool_test, test/cases/helper.rb sets it)
            let slot: &mut Value = match owner_thread() {
                Some(c) => &mut find(c).unwrap().interrupt,
                None => unsafe { &mut *(&raw mut MAIN_INTERRUPT) },
            };
            if *slot == e {
                *slot = Value::NIL;
            }
            Err(raise_value(th, e))
        }
        Some(t) => Ok(Some(t.value)),
        None => Ok(Some(Value::NIL)),
    }
}
/// Thread.pass: let every other runnable thread run once.
pub fn sched_pass(th: &mut Thread) -> R<()> {
    if let Some(owner) = owner_thread() {
        // a voluntary switch: this thread is doing work
        unsafe { PROGRESS = true };
        if current_thread().is_some() {
            coro_yield(th, Value::NIL)?;
        } else {
            coro_park(th, owner)?;
        }
        return check_interrupt(th);
    }
    for i in 0..threads().len() {
        if i < threads().len() && !threads()[i].done && matches!(coro_state(threads()[i].ctx), Some(CoroState::Suspended | CoroState::Created)) && !coro_in_chain(threads()[i].ctx) {
            run_one(th, i);
        }
    }
    // the main thread's Thread.pass is an interrupt check too (trap handlers, and a
    // Thread#raise from the thread that just ran: Timeout's watcher interrupting a
    // computing main thread through the time slice, tests/stdlib/compat6_timeout_*.rb)
    check_interrupt(th)
}
/// Time slice (CRuby TIME_QUANTUM: 100 ms; compat4: a thread spinning in a loop starved
/// every other green thread). Once a green thread exists, a timer OS thread sets
/// `INTERRUPT_TIMESLICE` in the VM thread's `ThreadHead::interrupt` every quantum; the
/// next poll (loop back edges: `Inst::Poll` -> `jd_rt_poll`) or block yield (`sched_tick`
/// in call.rs `yield_`) sees it and switches like Thread.pass. Bit 0 belongs to JDGC.
pub const INTERRUPT_TIMESLICE: u64 = 1 << 1;
static mut SLICE_START: Option<Instant> = None;
const TIME_QUANTUM: Duration = Duration::from_millis(100);
static TIMER_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Address of the VM thread's interrupt word (for the timer thread).
static TIMER_WORD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn timer_start(th: &mut Thread) {
    TIMER_WORD.store(&mut th.head.interrupt as *mut u64 as usize, std::sync::atomic::Ordering::SeqCst);
    // one timer per process (a forked child has none: started again there)
    let pid = std::process::id();
    if TIMER_PID.swap(pid, std::sync::atomic::Ordering::SeqCst) != pid {
        let _ = std::thread::Builder::new().name("jdruby-timeslice".into()).spawn(|| loop {
            std::thread::sleep(TIME_QUANTUM);
            if TIMER_ALIVE.load(std::sync::atomic::Ordering::Relaxed) {
                let w = TIMER_WORD.load(std::sync::atomic::Ordering::Relaxed);
                if w != 0 {
                    unsafe { std::sync::atomic::AtomicU64::from_ptr(w as *mut u64).fetch_or(INTERRUPT_TIMESLICE, std::sync::atomic::Ordering::SeqCst) };
                }
            }
        });
    }
}
/// Some green thread is alive (set by the scheduler; the timer only fires then).
static TIMER_ALIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[inline]
pub fn sched_tick(th: &mut Thread) -> R<()> {
    if th.head.interrupt & INTERRUPT_TIMESLICE == 0 {
        return Ok(());
    }
    sched_tick_slow(th)
}
/// Set while a native callback borrowed the VM from a foreign OS thread (jdruby-native
/// `foreign`): no time-slice switch then (coroutine stacks belong to the VM thread).
pub static PREEMPT_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The time-slice interrupt is pending: clear it and switch if another thread can run.
#[cold]
pub fn sched_tick_slow(th: &mut Thread) -> R<()> {
    unsafe { std::sync::atomic::AtomicU64::from_ptr(&mut th.head.interrupt).fetch_and(!INTERRUPT_TIMESLICE, std::sync::atomic::Ordering::SeqCst) };
    if PREEMPT_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    // no time-slice switch while a require / autoload runs: other threads could see a
    // half-loaded file's constants (app_flow under load: NameError for an autoloaded
    // ActiveRecord constant from a second puma thread). Loads only switch where they block.
    if crate::class::autoloads_active() || crate::entry::features_loading() {
        return Ok(());
    }
    let alive = threads().iter().any(|t| !t.done);
    TIMER_ALIVE.store(alive, std::sync::atomic::Ordering::Relaxed);
    if !alive {
        return Ok(());
    }
    // a thread resumed less than a quantum ago keeps running
    if unsafe { *(&raw mut SLICE_START) }.is_some_and(|s| s.elapsed() < TIME_QUANTUM / 2) {
        return Ok(());
    }
    let r = sched_pass(th);
    unsafe { SLICE_START = Some(Instant::now()) };
    r
}
/// Is any green thread other than the running one still alive?
pub fn sched_others_alive() -> bool {
    let cur = current_thread();
    threads().iter().any(|t| !t.done && Some(t.ctx) != cur) || cur.is_some()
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
