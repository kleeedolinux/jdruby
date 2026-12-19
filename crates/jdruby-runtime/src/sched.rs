//! Green threads on coroutines (first step towards real threads).
//!
//! Every Ruby Thread other than the main one is a coroutine (`fiber.rs`)
//! registered here. They run on the one OS thread that owns the VM, so
//! `main_thread()` and every runtime structure stay single-threaded (the
//! "global VM lock" is implicit). A thread runs until it blocks: the
//! blocking primitives (`sched_wait`, `sched_join`, `sched_pass`,
//! `sched_sleep`) switch to the other runnable threads. The main thread
//! drives the others whenever it blocks. At exit it drives their cleanup
//! after at_exit. Time-slice polls also let other threads run.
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
    done: bool,
    interrupts: Interrupts,
    /// Deadline of the wait this thread is blocked in, if any.
    deadline: Option<Instant>,
    /// Parked in `sched_wait` (Thread#status "sleep"); a thread that only
    /// yielded in Thread.pass or has not started yet is runnable ("run").
    blocked: bool,
    /// Thread#name for the OS (prctl PR_SET_NAME, at most 15 bytes + NUL); empty = unnamed.
    os_name: [u8; 16],
}

#[derive(Clone, Copy)]
enum Timing {
    Immediate,
    OnBlocking,
    Never,
}

/// Interrupts belong to the Ruby thread, including while one of its fibers
/// runs. Check the innermost mask first and the most specific class within
/// that mask. A deferred exception must not hide a later unmasked one.
struct Interrupts {
    queue: Vec<Value>,
    masks: Vec<Vec<(Value, Timing)>>,
    held: usize,
}
impl Interrupts {
    const fn new() -> Self {
        Self { queue: Vec::new(), masks: Vec::new(), held: 0 }
    }
    fn visit(&self, v: &mut jdruby_gc::Visitor) {
        for &e in &self.queue {
            v.visit_value(e);
        }
        for &(key, _) in self.masks.iter().flatten() {
            v.visit_value(key);
        }
    }
    fn class(e: Value) -> Value {
        // CRuby represents Thread#kill as a tagged integer. Object masks
        // include it, Exception masks leave it alone.
        if is_kind(e, Kind::Internal) { vm().c.integer } else { class_of(e) }
    }
    fn enabled(&self, e: Value, blocking: bool) -> bool {
        for mask in self.masks.iter().rev() {
            for &cls in ancestors(Self::class(e)) {
                if let Some((_, when)) = mask.iter().find(|&&(k, _)| k == cls) {
                    return match when {
                        Timing::Immediate => true,
                        Timing::OnBlocking => blocking,
                        Timing::Never => false,
                    };
                }
            }
        }
        true
    }
    fn take(&mut self, blocking: bool) -> Option<Value> {
        if self.held != 0 {
            return None;
        }
        let i = self.queue.iter().position(|&e| self.enabled(e, blocking))?;
        Some(self.queue.remove(i))
    }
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
static mut MAIN_INTERRUPTS: Interrupts = Interrupts::new();
/// A file number can be reused before a sleeping thread resumes. The
/// generation belongs to this live set of waits, not to every fd ever used.
struct FdWait {
    fd: i32,
    events: i16,
    count: u32,
    generation: u64,
}
static mut FD_WAITS: Vec<FdWait> = Vec::new();

/// Called on the VM thread when a Ruby IO closes or replaces a descriptor.
pub fn sched_fd_closed(fd: i32) {
    let waits = unsafe { &mut *(&raw mut FD_WAITS) };
    for wait in waits.iter_mut().filter(|wait| wait.fd == fd) {
        wait.generation = wait.generation.wrapping_add(1);
        unsafe { PROGRESS = true };
    }
}
static ONCE: std::sync::Once = std::sync::Once::new();

/// Core terminates the other threads after at_exit and before finalizers.
/// This hook belongs to orderly process exit only (never exit! or fork).
pub static TERMINATE_THREADS: std::sync::OnceLock<fn(&mut Thread)> = std::sync::OnceLock::new();
/// The C API starts native entry points directly, even when Thread.start
/// is overridden in Ruby. A C entry point cannot be a reusable block.
pub static START_NATIVE_THREAD: std::sync::OnceLock<fn(&mut Thread, Value) -> R> = std::sync::OnceLock::new();
/// C extensions must use the same shareability rules as Ruby without
/// having to dispatch to (possibly overridden) Ractor singleton methods.
pub static RACTOR_SHAREABLE: std::sync::OnceLock<fn(Value) -> bool> = std::sync::OnceLock::new();
pub static MAKE_RACTOR_SHAREABLE: std::sync::OnceLock<fn(&mut Thread, Value, bool) -> R> = std::sync::OnceLock::new();

unsafe fn roots(v: &mut jdruby_gc::Visitor) {
    for t in (*(&raw const THREADS)).iter() {
        v.visit_value(t.ctx);
        t.interrupts.visit(v);
    }
    v.visit_value(ROOT_LOCALS);
    (*(&raw const MAIN_INTERRUPTS)).visit(v);
}
fn threads() -> &'static mut Vec<GThread> {
    unsafe { &mut *(&raw mut THREADS) }
}
fn find(ctx: Value) -> Option<&'static mut GThread> {
    threads().iter_mut().find(|t| t.ctx == ctx)
}
fn interrupts(ctx: Value) -> &'static mut Interrupts {
    if ctx.is_nil() {
        unsafe { &mut *(&raw mut MAIN_INTERRUPTS) }
    } else {
        &mut find(ctx).unwrap().interrupts
    }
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
    sched_try_spawn(class, f, data).expect("cannot allocate a thread stack")
}
/// Fallible entry point used by Thread.new. A failed allocation must
/// not leave a scheduler context, timer, or Thread.list entry behind.
pub fn sched_try_spawn(class: Value, f: CoroFn, data: Value) -> Option<Value> {
    ONCE.call_once(|| jdruby_gc::add_root_provider(roots));
    let ctx = crate::fiber::coro_try_new(class, f, data)?;
    let masks = interrupts(sched_current()).masks.clone();
    let interrupts = Interrupts { masks, ..Interrupts::new() };
    threads().push(GThread { ctx, done: false, interrupts, deadline: None, blocked: false, os_name: [0; 16] });
    timer_start(main_thread());
    TIMER_ALIVE.store(true, std::sync::atomic::Ordering::Relaxed);
    Some(ctx)
}
/// Context of the running thread (nil = main thread).
pub fn sched_current() -> Value {
    // a Fiber running inside a green thread belongs to that thread (Thread.current)
    owner_thread().unwrap_or(Value::NIL)
}
/// Execution context visible to Thread#backtrace and Thread#[].
pub fn sched_active_coro(ctx: Value) -> Value {
    let running = sched_current();
    if ctx == running {
        coro_current()
    } else if ctx.is_nil() {
        crate::fiber::coro_driver(running)
    } else {
        crate::fiber::coro_parked(ctx).unwrap_or(ctx)
    }
}
pub fn sched_alive(ctx: Value) -> bool {
    find(ctx).is_some_and(|t| !t.done)
}
fn outcome(ctx: Value) -> Option<Result<Value, Value>> {
    coro_payload(ctx)?.thread_result
}
/// "run" (running or runnable), "sleep" (blocked in a wait), false (finished
/// normally), nil (ended by an exception) — Thread#status.
pub fn sched_status(ctx: Value) -> Value {
    match find(ctx) {
        Some(GThread { done: true, .. }) | None => if matches!(outcome(ctx), Some(Err(_))) { Value::NIL } else { Value::FALSE },
        Some(t) if Some(t.ctx) == current_thread() => str_from("run"),
        Some(t) if t.blocked => str_from("sleep"),
        Some(_) => str_from("run"),
    }
}
/// Call in the child right after fork(2): like CRuby only the forking thread
/// survives; every other green thread is finished (status false, value nil)
/// without unwinding, so its `ensure` never runs in the child.
pub fn sched_after_fork() {
    let cur = owner_thread();
    for t in threads().iter_mut() {
        if Some(t.ctx) != cur && !t.done {
            t.done = true;
            t.interrupts = Interrupts::new();
            t.deadline = None;
            t.blocked = false;
        }
    }
    unsafe {
        if cur.is_none() {
            (*(&raw mut FD_WAITS)).clear();
        }
        (*(&raw mut MAIN_INTERRUPTS)).queue.clear();
    }
    // The child cannot wait for an initializer on a discarded thread.
    vm().regexp_owners.retain(|_, owner| *owner == cur.unwrap_or(Value::NIL));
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
/// Thread#kill, so `ensure` blocks run). Returns false if the thread has finished.
pub fn sched_interrupt(ctx: Value, exc: Value) -> bool {
    if !ctx.is_nil() && !sched_alive(ctx) {
        return false;
    }
    ONCE.call_once(|| jdruby_gc::add_root_provider(roots));
    interrupts(ctx).queue.push(exc);
    // The main thread may be in sched_wait's round. Delivery is progress,
    // including when a timeout watcher interrupted the driver itself.
    unsafe { PROGRESS = true };
    true
}
pub fn sched_pending_interrupt(ctx: Value, class: Option<Value>) -> bool {
    if !ctx.is_nil() && !sched_alive(ctx) {
        return false;
    }
    interrupts(ctx).queue.iter().any(|&e| class.is_none_or(|c| class_includes(Interrupts::class(e), c)))
}
/// Thread.handle_interrupt. Keep the mask in force across yields and remove
/// it on every exit path, including exceptions and nonlocal returns.
pub fn sched_handle_interrupt(th: &mut Thread, hash: Value, block: Value) -> R {
    let mut mask = Vec::new();
    for (cls, sym) in hash_pairs(hash) {
        let timing = if sym == intern("immediate") {
            Timing::Immediate
        } else if sym == intern("on_blocking") {
            Timing::OnBlocking
        } else if sym == intern("never") {
            Timing::Never
        } else {
            return Err(th.arg_error("unknown mask signature"));
        };
        mask.push((cls, timing));
    }
    if mask.is_empty() {
        return yield1(th, block, Value::NIL);
    }
    ONCE.call_once(|| jdruby_gc::add_root_provider(roots));
    let ctx = sched_current();
    interrupts(ctx).masks.push(mask);
    // The VM checks pending interrupts at a safepoint inside the block
    // (including its return), then again with the outer mask restored.
    let mut result = yield1(th, block, Value::NIL);
    let _g = root_scope();
    let pending = root(th.clear_pending());
    if let Err(e) = sched_check_interrupt(th, false) {
        result = Err(e);
    } else {
        th.head.pending = pending;
    }
    interrupts(ctx).masks.pop();
    let pending = root(th.clear_pending());
    sched_check_interrupt(th, false)?;
    th.head.pending = pending;
    result
}
/// Mutex#sleep has to own the mutex again before async exceptions can run.
pub fn sched_uninterruptible<T>(th: &mut Thread, body: impl FnOnce(&mut Thread) -> R<T>) -> R<T> {
    let ctx = sched_current();
    interrupts(ctx).held += 1;
    let r = body(th);
    interrupts(ctx).held -= 1;
    r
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
pub fn sched_check_interrupt(th: &mut Thread, blocking: bool) -> R<()> {
    let ctx = sched_current();
    if ctx.is_nil() && interrupts(ctx).held == 0 {
        sched_run_main_traps(th)?;
    }
    let Some(e) = interrupts(ctx).take(blocking) else { return Ok(()) };
    Err(raise_in_context(th, e))
}
/// rb_exc_raise sends #exception again in the receiving thread or fiber.
/// Internal unwind tokens pass through without any Ruby calls.
pub fn raise_in_context(th: &mut Thread, e: Value) -> Exc {
    if e.is_heap() && kind_of_heap(e) != Kind::Internal as u8 {
        let _g = root_scope();
        match call(th, root(e), sym::EXCEPTION, &[]) {
            Ok(exc) if is_exception(exc) => return raise_value(th, exc),
            Ok(_) => return th.type_error("exception object expected"),
            Err(failure) => return failure,
        }
    }
    th.head.pending = e;
    Exc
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
        t.interrupts = Interrupts::new();
        // A suspended Fiber abandoned by the exiting thread never unwinds.
        vm().regexp_owners.retain(|_, owner| *owner != ctx);
        unsafe { PROGRESS = true };
        let result = r.map_err(|_| th.clear_pending());
        coro_payload(ctx).unwrap().thread_result = Some(result);
        wb(ctx, result.unwrap_or_else(|v| v));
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
    wait_impl(th, ready, deadline, true)
}
fn wait_impl(th: &mut Thread, ready: &mut dyn FnMut() -> bool, deadline: Option<Instant>, fiber_hooks: bool) -> R<bool> {
    loop {
        sched_check_interrupt(th, false)?;
        if ready() {
            return Ok(true);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(false);
        }
        sched_check_interrupt(th, true)?;
        if let Some(h) = unsafe { FIBER_BLOCK_HOOK }.filter(|_| fiber_hooks) {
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
            sched_check_interrupt(th, true)?;
            if ready() {
                unsafe { PROGRESS = true };
                return Ok(true);
            }
            continue;
        }
        // the main thread (or a Fiber on it) drives one round; meanwhile it is
        // blocked (Thread.main.status == "sleep" as seen by the other threads)
        let _round = DriverRound::enter();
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
                    sched_check_interrupt(th, true)?;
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
// The driver indexes THREADS over a full round. A trap can recursively
// enter a wait or Thread.pass, so compact only on the outermost return.
static mut DRIVER_DEPTH: usize = 0;
struct DriverRound;
impl DriverRound {
    fn enter() -> Self {
        unsafe { DRIVER_DEPTH += 1 };
        DriverRound
    }
}
impl Drop for DriverRound {
    fn drop(&mut self) {
        unsafe {
            DRIVER_DEPTH -= 1;
            if DRIVER_DEPTH == 0 {
                threads().retain(|t| !t.done);
            }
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
    let waits: Vec<(i32, i16)> = unsafe { (*(&raw const FD_WAITS)).iter().map(|w| (w.fd, w.events)).collect() };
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
    wait_fd_impl(th, fd, events, deadline, true, None)
}
/// Observe interrupts without consuming them. A blocking C region must first
/// finish its unblock callback and release any references to the caller's
/// stack. rb_thread_call_without_gvl2 also defers raising to the next check.
pub fn sched_native_interrupted(ctx: Value) -> bool {
    if ctx.is_nil() && unsafe { !(*(&raw const MAIN_TRAPS)).is_empty() } {
        return true;
    }
    if !ctx.is_nil() && !sched_alive(ctx) {
        return false;
    }
    let ints = interrupts(ctx);
    ints.queue.iter().any(|&e| ints.enabled(e, true))
}
/// The C API's private completion socket has no Ruby IO object. Keep
/// running the other Ruby threads while the native worker finishes,
/// without calling a Fiber scheduler on the worker's internal descriptor.
/// None indicates an interrupt, Some(false) a timeout.
pub fn sched_wait_native(th: &mut Thread, fd: i32, deadline: Option<Instant>, interruptible: bool) -> R<Option<bool>> {
    let watch = interruptible.then(sched_current).filter(|&c| interrupts(c).held == 0);
    sched_uninterruptible(th, |th| {
        let r = wait_fd_impl(th, fd, 1 /* POLLIN */, deadline, false, watch)?;
        Ok((r >= 0).then_some(r != 0))
    })
}
fn wait_fd_impl(th: &mut Thread, fd: i32, events: i16, deadline: Option<Instant>, fiber_hooks: bool, watch: Option<Value>) -> R<i16> {
    let mut rev = poll_now(fd, events);
    if rev != 0 {
        return Ok(rev);
    }
    if let Some(h) = unsafe { FIBER_IO_HOOK }.filter(|_| fiber_hooks) {
        if let Some(r) = h(th, fd, events, deadline) {
            return r;
        }
    }
    let w = unsafe { &mut *(&raw mut FD_WAITS) };
    let matches = |e: &FdWait| e.fd == fd && e.events == events;
    let generation = match w.iter_mut().find(|e| matches(e)) {
        Some(e) => { e.count += 1; e.generation }
        None => { w.push(FdWait { fd, events, count: 1, generation: 0 }); 0 }
    };
    let mut closed = false;
    let r = wait_impl(th, &mut || {
        // Private completion fds owned by native workers bypass Ruby IO.
        if fiber_hooks {
            let waits = unsafe { &*(&raw const FD_WAITS) };
            if waits.iter().any(|e| matches(e) && e.generation != generation) {
                closed = true;
                return true;
            }
        }
        rev = poll_now(fd, events);
        if rev == 0 && watch.is_some_and(sched_native_interrupted) {
            rev = -1;
        }
        rev != 0
    }, deadline, fiber_hooks);
    let w = unsafe { &mut *(&raw mut FD_WAITS) };
    if let Some(i) = w.iter().position(matches) {
        w[i].count -= 1;
        if w[i].count == 0 {
            w.swap_remove(i);
        }
    }
    r?;
    if closed {
        return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
    }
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
    let _g = root_scope();
    root(ctx);
    if Some(ctx) == current_thread() {
        return Err(th.raise(vm().c.runtime_error, "Target thread must not be current thread"));
    }
    let ok = sched_wait(th, &mut || find(ctx).is_none_or(|t| t.done), deadline)?;
    if !ok {
        return Ok(None);
    }
    match outcome(ctx) {
        Some(Err(e)) => {
            // abort_on_exception also queued this exception for the joiner (the main
            // thread): CRuby raises it once there; drop the queued copy (compat5:
            // activerecord connection_pool_test, test/cases/helper.rb sets it)
            let q = &mut interrupts(sched_current()).queue;
            if let Some(i) = q.iter().position(|&p| p == e) {
                q.remove(i);
            }
            Err(raise_in_context(th, e))
        }
        Some(Ok(v)) => Ok(Some(v)),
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
        return sched_check_interrupt(th, false);
    }
    let _round = DriverRound::enter();
    for i in 0..threads().len() {
        if i < threads().len() && !threads()[i].done && matches!(coro_state(threads()[i].ctx), Some(CoroState::Suspended | CoroState::Created)) && !coro_in_chain(threads()[i].ctx) {
            run_one(th, i);
        }
    }
    // the main thread's Thread.pass is an interrupt check too (trap handlers, and a
    // Thread#raise from the thread that just ran: Timeout's watcher interrupting a
    // computing main thread through the time slice, tests/stdlib/compat6_timeout_*.rb)
    sched_check_interrupt(th, false)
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
    let cur = owner_thread();
    threads().iter().any(|t| !t.done && Some(t.ctx) != cur) || cur.is_some()
}
/// Kernel#sleep inside threads: other threads run while this one sleeps.
pub fn sched_sleep(th: &mut Thread, d: Duration) -> R<()> {
    let end = Instant::now() + d;
    if threads().iter().all(|t| t.done) && current_thread().is_none() {
        sched_check_interrupt(th, true)?;
        jdruby_gc::blocking_enter(th.head_ptr());
        std::thread::sleep(d);
        jdruby_gc::blocking_leave(th.head_ptr());
        return Ok(());
    }
    sched_wait(th, &mut || Instant::now() >= end, Some(end))?;
    Ok(())
}
