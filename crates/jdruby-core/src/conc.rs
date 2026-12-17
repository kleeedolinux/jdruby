//! Thread, Mutex, Queue, SizedQueue, ConditionVariable, Monitor, Fiber.
//!
//! Threads are the runtime's cooperative green threads (jdruby-runtime sched.rs):
//! each Thread object owns a scheduler context (`__ctx`, a coroutine) whose
//! locals slot points back at the Thread. A thread runs until it blocks
//! (join/value, Mutex#lock, Queue#pop, ConditionVariable#wait, sleep, Thread.pass);
//! there is no preemption. Fibers are plain coroutines (fiber.rs).
use crate::util::*;
use jdruby_runtime::*;
use std::time::{Duration, Instant};

fn iv(s: Value, n: &str) -> Value {
    ivar_get(s, intern(n))
}
fn set(s: Value, n: &str, v: Value) {
    ivar_set_raw(s, intern(n), v);
}
static FATAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn fatal_class() -> Value {
    Value(FATAL.load(std::sync::atomic::Ordering::Relaxed))
}
static MAIN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn main_thread_obj() -> Value {
    Value(MAIN.load(std::sync::atomic::Ordering::Relaxed))
}
/// The running Ruby Thread object.
pub fn current() -> Value {
    let ctx = sched_current();
    if ctx.is_nil() {
        return main_thread_obj();
    }
    let t = *sched_locals(ctx);
    if t.is_nil() { main_thread_obj() } else { t }
}
fn thread_obj(cls: Value) -> Value {
    let t = new_object(cls);
    set(t, "__locals", hash_new());
    set(t, "__name", Value::NIL);
    t
}
fn ctx_of(t: Value) -> Value {
    iv(t, "__ctx")
}
fn deadline_of(th: &mut Thread, v: Option<Value>) -> R<Option<Instant>> {
    match v {
        Some(v) if !v.is_nil() => {
            let f = expect_f64(th, v)?;
            Ok(Some(Instant::now() + Duration::from_secs_f64(f.max(0.0))))
        }
        _ => Ok(None),
    }
}
/// Body of every green thread: data = [thread, block, args].
fn thread_body(th: &mut Thread, data: Value, _arg: Value) -> R {
    let d = ary_ref(data).to_vec();
    let (t, b, args) = (d[0], d[1], ary_ref(d[2]).to_vec());
    let _ = trace_fire(th, trace_ev::THREAD_BEGIN, std::ptr::null_mut(), Value::NIL);
    let mut r = call_proc(th, b, &args, Value::NIL);
    // release the mutexes this thread still holds, waking scheduler waiters
    let h = iv(t, "__held");
    if is_array(h) && !ary_ref(h).is_empty() {
        let p = th.head.pending;
        for m in ary_ref(h).to_vec() {
            if iv(m, "__owner") == t {
                set(m, "__owner", Value::NIL);
                let w = iv(m, "__fwait");
                if is_array(w) && !ary_ref(w).is_empty() {
                    let e = ary_ref(w)[0];
                    let (f, sch) = (ary_ref(e)[0], ary_ref(e)[1]);
                    let _ = call_str(th, sch, "unblock", &[m, f]);
                }
            }
        }
        ary(h).clear();
        th.head.pending = p;
    }
    // fibers joining this thread through their scheduler get scheduler.unblock
    let w = iv(t, "__fjoin");
    if is_array(w) && !ary_ref(w).is_empty() {
        let p = th.head.pending;
        for e in ary_ref(w).to_vec() {
            let (f, sch, jt) = (ary_ref(e)[0], ary_ref(e)[1], ary_ref(e)[2]);
            let _ = call_str(th, sch, "unblock", &[jt, f]);
            th.head.pending = p;
        }
    }
    if r.is_ok() && !iv(t, "__scheduler").is_nil() {
        // a thread's scheduler is closed when the thread finishes (it runs what is left)
        if let Err(e) = scheduler_close(th, t) {
            r = Err(e);
        }
    }
    if r.is_ok() {
        // TracePoint :thread_end (only on a normal end: hooks must not run with a pending exit)
        let _ = trace_fire(th, trace_ev::THREAD_END, std::ptr::null_mut(), Value::NIL);
    }
    if r.is_err() && is_kill_token(th.pending()) {
        // Thread#kill: ensure blocks have run; the thread ends normally with nil
        th.clear_pending();
        return Ok(Value::NIL);
    }
    if r.is_err() && is_a(th.pending(), vm().c.system_exit) {
        // `exit` in a thread ends the process: CRuby re-raises it in the main thread
        let p = th.clear_pending();
        sched_interrupt(Value::NIL, p);
        return Ok(Value::NIL);
    }
    if r.is_err() {
        let p = th.pending();
        if is_exception(p) && !is_a(p, vm().c.system_exit) {
            let report = iv(t, "__report");
            let global = ivar_get(vm().c.thread, intern("__report_all"));
            let on = if report.is_nil() { global.is_nil() || global.truthy() } else { report.truthy() };
            if on {
                let msg = format!("{} terminated with exception (report_on_exception is true):\n{}", t_inspect_str(t), format_exception(th, p));
                th.head.pending = Value::NIL;
                let _ = crate::io::write_err(th, msg.as_bytes());
                th.head.pending = p;
            }
            // abort_on_exception (the thread's or Thread.abort_on_exception): the
            // exception is raised in the main thread too (CRuby rb_threadptr_raise main)
            let abort = iv(t, "__abort").truthy() || ivar_get(vm().c.thread, intern("__abort_all")).truthy();
            if abort {
                sched_interrupt(Value::NIL, p);
            }
        }
    }
    r
}
fn t_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.raise(vm().c.thread_error, "must be called with a block"));
    }
    let _g = root_scope();
    let t = root(thread_obj(c));
    // the block's file:line for #inspect / #to_s (rb_thread_to_s)
    if let Ok(loc) = call_str(th, b, "source_location", &[]) {
        if is_array(loc) && ary_ref(loc).len() >= 2 && is_string(ary_ref(loc)[0]) {
            let s = format!("{}:{}", str_lossy(ary_ref(loc)[0]), inspect_str(th, ary_ref(loc)[1])?);
            set(t, "__loc", str_from(s));
        }
    }
    let data = root(ary_new(vec![t, b, ary_new(a.to_vec())]));
    // a new Thread starts with a copy of the creating fiber's storage (CRuby
    // thread_create_core: storage = rb_fiber_storage_get dup; compat7)
    let cur = fiber_storage();
    if hash_len(cur) > 0 {
        let d = call_str(th, cur, "dup", &[])?;
        set(t, "__fstore", d);
    }
    let ctx = sched_spawn(vm().c.object, thread_body, data);
    *sched_locals(ctx) = t;
    set(t, "__ctx", ctx);
    // registry for Thread.list (held by the Thread class, so GC-reachable)
    let tc = vm().c.thread;
    let mut all = ivar_get(tc, intern("__all"));
    if !is_array(all) {
        all = ary_new(vec![]);
        ivar_set_raw(tc, intern("__all"), all);
    }
    ary_push(all, t);
    Ok(t)
}
/// Thread.list: the main thread plus every started thread that is still alive.
fn t_list(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let tc = vm().c.thread;
    let all = ivar_get(tc, intern("__all"));
    let mut live = vec![main_thread_obj()];
    if is_array(all) {
        let alive: Vec<Value> = ary_ref(all).iter().copied().filter(|&t| { let st = t_status_v(t); !(st.is_nil() || st == Value::FALSE) }).collect();
        ary_replace(all, alive.clone());
        live.extend(alive);
    }
    Ok(ary_new(live))
}
/// There is no preemption: a thread that polls another one's status in a busy loop
/// (`Thread.list.each {...} while t.alive?`) would starve it forever. Every 256th poll
/// of another thread's status gives the others a turn, as a CRuby time slice would.
fn spin_yield(th: &mut Thread, t: Value) -> R<()> {
    static mut POLLS: u32 = 0;
    if t != current() {
        let n = unsafe {
            POLLS = POLLS.wrapping_add(1);
            POLLS
        };
        if n % 256 == 0 {
            sched_pass(th)?;
        }
    }
    Ok(())
}
fn t_status_v(t: Value) -> Value {
    if t == main_thread_obj() {
        return str_from(if t != current() && sched_main_blocked() { "sleep" } else { "run" });
    }
    // a killed thread still running its ensure blocks is "aborting"
    // (CRuby THREAD_TO_KILL; AR rolls back a transaction on it)
    let killed = iv(t, "__killed").truthy();
    if t == current() {
        return str_from(if killed { "aborting" } else { "run" });
    }
    let ctx = ctx_of(t);
    if ctx.is_nil() {
        return Value::FALSE;
    }
    let st = sched_status(ctx);
    // ...but one that sleeps inside such an ensure block is "sleep" (CRuby)
    if killed && st.truthy() && str_lossy(st) != "sleep" {
        return str_from("aborting");
    }
    st
}
fn t_inspect_str(t: Value) -> String {
    let st = t_status_v(t);
    let s = if st.is_nil() || st == Value::FALSE { "dead".to_string() } else { str_lossy(st) };
    let name = iv(t, "__name");
    let n = if is_string(name) { format!("@{} ", str_lossy(name)) } else { String::new() };
    let loc = iv(t, "__loc");
    let l = if is_string(loc) { format!("{} ", str_lossy(loc)) } else { String::new() };
    format!("#<Thread:0x{:016x} {}{}{}>", t.0, n, l, s)
}
/// The pending value that unwinds a killed green thread: an uncatchable throw
/// (rescue does not see it, ensure blocks run), recognised in `thread_body`.
fn kill_tag() -> Value {
    intern("__jdruby_thread_kill__")
}
fn kill_token() -> Value {
    throw_new(THROW_CATCH, std::ptr::null_mut(), Value::NIL, kill_tag(), Value::NIL)
}
fn is_kill_token(p: Value) -> bool {
    is_internal(p, INT_THROW) && rthrow(p).kind == THROW_CATCH && rthrow(p).tag == kill_tag()
}
/// Thread#kill/exit/terminate: the target's current or next blocking call
/// unwinds (sched_interrupt); the current thread unwinds at once. Killing the
/// main thread exits the process (SystemExit), like CRuby.
fn t_kill(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    set(s, "__killed", Value::TRUE);
    let is_main = s == main_thread_obj();
    let exc = if is_main { exc_new(vm().c.system_exit, "exit") } else { kill_token() };
    if s == current() {
        if is_main {
            return Err(raise_value(th, exc));
        }
        th.head.pending = exc;
        return Err(Exc);
    }
    let ctx = if is_main { Value::NIL } else { ctx_of(s) };
    if is_main || !ctx.is_nil() {
        sched_interrupt(ctx, exc);
    }
    Ok(s)
}
/// Thread#raise(...): same arguments as Kernel#raise, delivered to the target
/// thread's current or next blocking call.
fn t_raise(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // like Kernel#raise: `cause:` is taken out, other keywords stay a Hash message
    // (they used to land in the backtrace slot)
    let e = raise_args_exc(th, a)?;
    if s == current() {
        return Err(raise_value(th, e));
    }
    let is_main = s == main_thread_obj();
    let ctx = if is_main { Value::NIL } else { ctx_of(s) };
    if is_main || !ctx.is_nil() {
        sched_interrupt(ctx, e);
    }
    Ok(Value::NIL)
}
fn t_join(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    if s == main_thread_obj() || s == current() {
        return Err(th.raise(vm().c.thread_error, "Target thread must not be current thread"));
    }
    let dl = deadline_of(th, a.first().copied())?;
    let ctx = ctx_of(s);
    if ctx.is_nil() {
        return Ok(s);
    }
    let sch = current_scheduler();
    if !sch.is_nil() && sched_alive(ctx) {
        // scheduler.block(thread, timeout); the finishing thread calls
        // scheduler.unblock(joiner's thread, fiber) (thread_body)
        let _g = root_scope();
        let entry = root(ary_new(vec![fiber_current(), sch, current()]));
        let mut w = iv(s, "__fjoin");
        if !is_array(w) {
            w = ary_new(vec![]);
            set(s, "__fjoin", w);
        }
        ary_push(w, entry);
        let tv = a.first().copied().unwrap_or(Value::NIL);
        let mut r = Ok(());
        while sched_alive(ctx) && !dl.is_some_and(|d| Instant::now() >= d) {
            if let Err(e) = call_str(th, sch, "block", &[s, tv]) {
                r = Err(e);
                break;
            }
        }
        let w = iv(s, "__fjoin");
        if let Some(p) = ary_ref(w).iter().position(|&x| x == entry) {
            ary(w).remove(p);
        }
        r?;
        if sched_alive(ctx) {
            return Ok(Value::NIL);
        }
    }
    match sched_join(th, ctx, dl)? {
        None => Ok(Value::NIL),
        Some(_) => Ok(s),
    }
}
fn t_value(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if s == main_thread_obj() || s == current() {
        return Err(th.raise(vm().c.thread_error, "Target thread must not be current thread"));
    }
    let ctx = ctx_of(s);
    if ctx.is_nil() {
        return Ok(Value::NIL);
    }
    Ok(sched_join(th, ctx, None)?.unwrap_or(Value::NIL))
}
/// Kernel#sleep backend: lets other green threads run.
pub fn sleep_for(th: &mut Thread, d: Option<Duration>) -> R<()> {
    match d {
        // Thread#wakeup/#run ends a timed sleep early too
        Some(d) if !sched_others_alive() => sched_sleep(th, d),
        Some(d) => {
            let t = current();
            set(t, "__wakeup", Value::FALSE);
            let end = Instant::now() + d;
            sched_wait(th, &mut || iv(t, "__wakeup").truthy() || Instant::now() >= end, Some(end))?;
            Ok(())
        }
        None => {
            let t = current();
            set(t, "__wakeup", Value::FALSE);
            let r = sched_wait(th, &mut || iv(t, "__wakeup").truthy(), None);
            match r {
                Ok(_) => Ok(()),
                Err(e) => {
                    // nothing else can run: the main thread sleeps for good
                    if sched_current().is_nil() && is_a(th.pending(), fatal_class()) {
                        th.clear_pending();
                        loop {
                            std::thread::sleep(Duration::from_secs(3600));
                        }
                    }
                    Err(e)
                }
            }
        }
    }
}
fn mutex_lock(th: &mut Thread, s: Value) -> R {
    // a loop that only locks and unlocks never blocks: give the others a turn now and
    // then (a CRuby time slice; Thread#raise reaches it: ruby/spec core/mutex/lock)
    static mut LOCKS: u32 = 0;
    let n = unsafe {
        LOCKS = LOCKS.wrapping_add(1);
        LOCKS
    };
    if n % 1024 == 0 && sched_others_alive() {
        sched_pass(th)?;
    }
    let cur = current();
    let o = iv(s, "__owner");
    if o.truthy() {
        let sch = current_scheduler();
        if o == cur {
            if iv(s, "__ofib") == coro_current() {
                return Err(th.raise(vm().c.thread_error, "deadlock; recursive locking"));
            }
            if sch.is_nil() {
                return Err(th.raise(vm().c.thread_error, "deadlock; lock already owned by another fiber belonging to the same thread"));
            }
        }
        if !sch.is_nil() {
            // scheduler.block(mutex, nil) until Mutex#unlock calls scheduler.unblock
            let _g = root_scope();
            let entry = root(ary_new(vec![fiber_current(), sch]));
            let mut w = iv(s, "__fwait");
            if !is_array(w) {
                w = ary_new(vec![]);
                set(s, "__fwait", w);
            }
            ary_push(w, entry);
            let mut r = Ok(());
            while iv(s, "__owner").truthy() {
                if let Err(e) = call_str(th, sch, "block", &[s, Value::NIL]) {
                    r = Err(e);
                    break;
                }
            }
            let w = iv(s, "__fwait");
            if let Some(p) = ary_ref(w).iter().position(|&x| x == entry) {
                ary(w).remove(p);
            }
            r?;
        } else {
            sched_wait(th, &mut || !iv(s, "__owner").truthy(), None)?;
        }
    }
    set(s, "__owner", cur);
    set(s, "__ofib", coro_current());
    // a thread that dies holding mutexes releases them (CRuby rb_threadptr_unlock_all_locking_mutexes)
    if cur != main_thread_obj() {
        let mut h = iv(cur, "__held");
        if !is_array(h) {
            h = ary_new(vec![]);
            set(cur, "__held", h);
        }
        ary_push(h, s);
    }
    Ok(s)
}
/// The running fiber holds Mutex `s` (CRuby 3.0+: Mutex ownership is per Fiber; `__ofib`
/// is the owning coroutine, nil for a thread's root). compat4
fn mutex_mine(s: Value) -> bool {
    iv(s, "__owner") == current() && iv(s, "__ofib") == coro_current()
}
fn mutex_unlock(th: &mut Thread, s: Value) -> R {
    if !mutex_mine(s) {
        if iv(s, "__owner").truthy() {
            return Err(th.raise(vm().c.thread_error, "Attempt to unlock a mutex which is locked by another thread/fiber"));
        }
        return Err(th.raise(vm().c.thread_error, "Attempt to unlock a mutex which is not locked"));
    }
    set(s, "__owner", Value::NIL);
    let h = iv(current(), "__held");
    if is_array(h) {
        if let Some(p) = ary_ref(h).iter().rposition(|&x| x == s) {
            ary(h).remove(p);
        }
    }
    let w = iv(s, "__fwait");
    if is_array(w) && !ary_ref(w).is_empty() {
        let e = ary_ref(w)[0];
        let (f, sch) = (ary_ref(e)[0], ary_ref(e)[1]);
        call_str(th, sch, "unblock", &[s, f])?;
    }
    Ok(s)
}
fn q_items(s: Value) -> Value {
    let a = iv(s, "__q");
    if is_array(a) {
        return a;
    }
    let a = ary_new(vec![]);
    set(s, "__q", a);
    a
}
fn q_push(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let tk = kw_get(th, kw, "timeout")?;
    q_timeout_check(th, tk)?;
    if a.get(1).is_some_and(|v| v.truthy()) && tk.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("can't set a timeout if non_block is enabled"));
    }
    if iv(s, "__closed").truthy() {
        return Err(th.raise(vm().c.closed_queue_error, "queue closed"));
    }
    let max = iv(s, "__max");
    if max.is_fixnum() && ary_ref(q_items(s)).len() as i64 >= max.as_fixnum() {
        if a.get(1).is_some_and(|v| v.truthy()) {
            return Err(th.raise(vm().c.thread_error, "queue full"));
        }
        let tmo = kw_get(th, kw, "timeout")?;
        let dl = deadline_of(th, tmo)?;
        q_waiting(s, 1);
        let r = sched_wait(th, &mut || iv(s, "__closed").truthy() || (ary_ref(q_items(s)).len() as i64) < iv(s, "__max").as_fixnum(), dl);
        q_waiting(s, -1);
        let ok = r?;
        if !ok {
            return Ok(Value::NIL);
        }
        if iv(s, "__closed").truthy() {
            return Err(th.raise(vm().c.closed_queue_error, "queue closed"));
        }
    }
    ary_push(q_items(s), a[0]);
    // wake a fiber waiting through its scheduler
    let w = iv(s, "__fwait");
    if is_array(w) && !ary_ref(w).is_empty() {
        let e = ary(w).remove(0);
        let (f, sch) = (ary_ref(e)[0], ary_ref(e)[1]);
        call_str(th, sch, "unblock", &[s, f])?;
    }
    Ok(s)
}
/// queue timeout: checked with rb_num2dbl up front, also when no wait follows
fn q_timeout_check(th: &mut Thread, t: Option<Value>) -> R<()> {
    let Some(v) = t else { return Ok(()) };
    if v.is_nil() || is_a(v, vm().c.numeric) {
        return Ok(());
    }
    let what = if is_string(v) { "string".to_string() } else if v == Value::TRUE { "true".to_string() } else if v == Value::FALSE { "false".to_string() } else { class_name(obj_class(v)) };
    Err(th.type_error(format!("no implicit conversion to float from {}", what)))
}
/// Queue#num_waiting bookkeeping: threads blocked in pop (or push of a full SizedQueue).
fn q_waiting(s: Value, d: i64) -> i64 {
    let n = iv(s, "__nw");
    let n = if n.is_fixnum() { n.as_fixnum() } else { 0 } + d;
    set(s, "__nw", fix(n.max(0)));
    n
}
fn q_pop(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let t = kw_get(th, kw, "timeout")?;
    q_timeout_check(th, t)?;
    let non_block = a.first().is_some_and(|v| v.truthy());
    if non_block && t.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("can't set a timeout if non_block is enabled"));
    }
    let items = q_items(s);
    if ary_ref(items).is_empty() {
        // non_block: "queue empty" even when the queue is closed (queue_do_pop)
        if non_block {
            return Err(th.raise(vm().c.thread_error, "queue empty"));
        }
        if iv(s, "__closed").truthy() {
            return Ok(Value::NIL);
        }
        let dl = deadline_of(th, t)?;
        let sch = current_scheduler();
        if !sch.is_nil() {
            // a non-blocking fiber waits through scheduler.block(queue, timeout); a push
            // calls scheduler.unblock(queue, fiber) (CRuby rb_fiber_scheduler_block)
            let _g = root_scope();
            let entry = root(ary_new(vec![fiber_current(), sch]));
            let mut w = iv(s, "__fwait");
            if !is_array(w) {
                w = ary_new(vec![]);
                set(s, "__fwait", w);
            }
            ary_push(w, entry);
            q_waiting(s, 1);
            let tv = t.unwrap_or(Value::NIL);
            let mut r = Ok(());
            while ary_ref(q_items(s)).is_empty() && !iv(s, "__closed").truthy() && !dl.is_some_and(|d| Instant::now() >= d) {
                if let Err(e) = call_str(th, sch, "block", &[s, tv]) {
                    r = Err(e);
                    break;
                }
            }
            q_waiting(s, -1);
            let w = iv(s, "__fwait");
            if let Some(p) = ary_ref(w).iter().position(|&x| x == entry) {
                ary(w).remove(p);
            }
            r?;
            if ary_ref(q_items(s)).is_empty() {
                return Ok(Value::NIL);
            }
            let items = q_items(s);
            return Ok(ary(items).remove(0));
        }
        q_waiting(s, 1);
        let r = sched_wait(th, &mut || !ary_ref(q_items(s)).is_empty() || iv(s, "__closed").truthy(), dl);
        q_waiting(s, -1);
        let ok = r?;
        if !ok || ary_ref(q_items(s)).is_empty() {
            return Ok(Value::NIL);
        }
    }
    let items = q_items(s);
    Ok(ary(items).remove(0))
}
fn cv_wait(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let m = a[0];
    let dl = deadline_of(th, a.get(1).copied())?;
    let _g = root_scope();
    let token = root(ary_new(vec![Value::FALSE]));
    let mut w = iv(s, "__waiters");
    if !is_array(w) {
        w = ary_new(vec![]);
        set(s, "__waiters", w);
    }
    ary_push(w, token);
    call_str(th, m, "unlock", &[])?;
    // Thread#wakeup/#run is a (spurious) wakeup of the waiter, as in CRuby
    let me = current();
    set(me, "__wakeup", Value::FALSE);
    let r = sched_wait(th, &mut || ary_ref(token)[0].truthy() || iv(me, "__wakeup").truthy(), dl);
    let w = iv(s, "__waiters");
    if let Some(p) = ary_ref(w).iter().position(|&x| x == token) {
        ary(w).remove(p);
    }
    call_str(th, m, "lock", &[])?;
    r?;
    Ok(s)
}
fn cv_signal(s: Value, all: bool) {
    let w = iv(s, "__waiters");
    if !is_array(w) {
        return;
    }
    while !ary_ref(w).is_empty() {
        let t = ary(w).remove(0);
        ary_set(t, 0, Value::TRUE);
        if !all {
            break;
        }
    }
}

// ---- Fiber --------------------------------------------------------------------------------
fn pack(a: &[Value]) -> Value {
    match a.len() {
        0 => Value::NIL,
        1 => a[0],
        _ => ary_new(a.to_vec()),
    }
}
fn fiber_body(th: &mut Thread, data: Value, arg: Value) -> R {
    // first resume: the transfer value is the args array
    let args = if is_array(arg) { ary_ref(arg).to_vec() } else { vec![arg] };
    // Fiber#kill before the first resume: the block never runs
    if iv(coro_current(), "__fkill").truthy() {
        return Ok(Value::NIL);
    }
    let r = call_proc(th, data, &args, Value::NIL);
    if r.is_err() && is_kill_token(th.pending()) && iv(coro_current(), "__fkill").truthy() {
        // Fiber#kill (not Thread#kill: that one ends the whole thread): ensure blocks
        // ran; the fiber ends with nil
        th.clear_pending();
        return Ok(Value::NIL);
    }
    r
}
/// Fiber#transfer request left by a fiber that switched away (target, value): the
/// code that resumed it (Fiber#resume or a root-level transfer) runs the target next.
static mut TRANSFER_REQ: Option<(Value, Value)> = None;
fn fiber_error_cls() -> Value {
    const_get_own(vm().c.object, intern("FiberError")).unwrap()
}
/// Fiber#transfer(*args): switch to `f` without a resume/yield pairing. A transferred
/// fiber that finishes returns control to whoever started the transfer chain.
fn f_transfer(th: &mut Thread, f: Value, a: &[Value], _b: Value) -> R {
    let cur = fiber_current();
    let is_root = coro_payload(cur).is_none() || cur == root_fiber();
    let created = coro_state(f) == Some(CoroState::Created);
    let v = if created { ary_new(a.to_vec()) } else { pack(a) };
    if f == cur {
        return Ok(pack(a));
    }
    let f_root = coro_payload(f).is_none() || f == root_fiber();
    if !f_root {
        match coro_state(f) {
            Some(CoroState::Done) => return Err(th.raise(fiber_error_cls(), "dead fiber called")),
            _ if coro_in_chain(f) => return Err(th.raise(fiber_error_cls(), "attempt to transfer to a resuming fiber")),
            Some(CoroState::Suspended) if !iv(f, "__transferred").truthy() => return Err(th.raise(fiber_error_cls(), "attempt to transfer to a yielding fiber")),
            _ => {}
        }
    }
    if is_root {
        if f_root {
            return Ok(pack(a));
        }
        set(f, "__transferred", Value::TRUE);
        let r = coro_resume(th, f, v)?;
        return transfer_loop(th, r);
    }
    // from inside a fiber: hand the request to our resumer and wait to be transferred back
    set(cur, "__transferred", Value::TRUE);
    unsafe { TRANSFER_REQ = Some((f, v)) };
    let r = coro_yield(th, Value::NIL)?;
    Ok(r)
}
/// After a resume returned: run pending transfer requests until one goes to a root fiber
/// or a transferred fiber finishes; returns the final value.
fn transfer_loop(th: &mut Thread, mut r: Value) -> R {
    let _g = root_scope();
    while let Some((f, v)) = unsafe { TRANSFER_REQ.take() } {
        if coro_payload(f).is_none() || f == root_fiber() {
            return Ok(v);
        }
        root(v);
        set(f, "__transferred", Value::TRUE);
        r = coro_resume(th, f, v)?;
    }
    Ok(r)
}
/// Fiber#kill (3.3): unwinds the fiber (its ensure blocks run) and terminates it.
fn f_kill(th: &mut Thread, f: Value, _a: &[Value], _b: Value) -> R {
    let Some(st) = coro_state(f) else {
        // a root fiber: killing it kills its thread
        let t = current();
        return call_str(th, t, "kill", &[]).map(|_| f);
    };
    match st {
        CoroState::Done => Ok(f),
        CoroState::Running if f == coro_current() => {
            set(f, "__fkill", Value::TRUE);
            th.head.pending = kill_token();
            Err(Exc)
        }
        CoroState::Running => Err(th.raise(const_get_own(vm().c.object, intern("FiberError")).unwrap(), "attempt to kill a resumed fiber")),
        _ => {
            if coro_in_chain(f) {
                return Err(th.raise(const_get_own(vm().c.object, intern("FiberError")).unwrap(), "attempt to kill a resuming fiber"));
            }
            set(f, "__fkill", Value::TRUE);
            coro_resume(th, f, Value::NIL)?;
            Ok(f)
        }
    }
}
fn f_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (_a, kw) = kwargs(th, a);
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    let given = match kw {
        Some(h) => hash_get(th, h, intern("storage"))?,
        None => None,
    };
    // Fiber.new(blocking: false) is the default: the fiber uses the thread's scheduler
    let blocking = match kw {
        Some(h) => hash_get(th, h, intern("blocking"))?.is_some_and(|v| v.truthy()),
        None => false,
    };
    let f = coro_new(c, fiber_body, b);
    set(f, "__blocking", bool_v(blocking));
    fiber_inherit_storage(th, f, given)?;
    set(f, "__fthread", current());
    // Fiber#inspect shows where the block was written ("#<Fiber:0x... file:line (created)>")
    let loc = call_str(th, b, "source_location", &[])?;
    if is_array(loc) && ary_ref(loc).len() == 2 {
        let (fl, ln) = (ary_ref(loc)[0], ary_ref(loc)[1]);
        set(f, "__floc", str_from(format!("{}:{}", str_lossy(fl), ln.as_fixnum())));
    }
    Ok(f)
}
/// Kernel#raise's argument rules (`cause:` keyword, other keywords a Hash message):
/// the exception Thread#raise and Fiber#raise deliver.
fn raise_args_exc(th: &mut Thread, a: &[Value]) -> R {
    let (mut a, kw) = kwargs(th, a);
    let cause = kw_get(th, kw, "cause")?;
    if let Some(h) = kw {
        let rest = call(th, h, intern("dup"), &[])?;
        call(th, rest, intern("delete"), &[intern("cause")])?;
        if hash_len(rest) > 0 {
            a.push(rest);
        }
    }
    // same checks as Kernel#raise (kernel.rs k_raise / eval.c exc_setup_cause)
    if cause.is_some() && a.is_empty() {
        return Err(th.arg_error("only cause is given with no arguments"));
    }
    if let Some(c) = cause {
        if !c.is_nil() && !is_exception(c) {
            return Err(th.type_error("exception object expected"));
        }
    }
    let e = crate::kernel::make_exception(th, &a)?;
    let e = if a.is_empty() && !is_exception(e) { exc_new(vm().c.runtime_error, "unhandled exception") } else { e };
    if let Some(c) = cause {
        if is_exception(e) {
            if c.is_nil() || c == e {
                if !ivar_defined(e, sym::IV_CAUSE) {
                    ivar_set_raw(e, sym::IV_CAUSE, Value::NIL);
                }
            } else {
                let mut x = c;
                let mut guard = 0;
                while is_exception(x) && guard < 100_000 {
                    guard += 1;
                    if x == e {
                        return Err(th.arg_error("circular causes"));
                    }
                    x = ivar_get(x, sym::IV_CAUSE);
                }
                ivar_set_raw(e, sym::IV_CAUSE, c);
            }
        }
    }
    Ok(e)
}
/// Fiber#raise(...): raises the exception in the fiber where it is suspended in
/// Fiber.yield (it resumes it), or at once when the fiber is the current one.
fn f_raise(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let fe = const_get_own(vm().c.object, intern("FiberError")).unwrap_or(vm().c.runtime_error);
    let ft = iv(s, "__fthread");
    if ft.truthy() && ft != current() {
        return Err(th.raise(fe, "fiber called across threads"));
    }
    let cur = s == root_fiber() || s == coro_current();
    if !cur {
        match coro_state(s) {
            Some(CoroState::Created) => return Err(th.raise(fe, "cannot raise exception on unborn fiber")),
            Some(CoroState::Done) | None => return Err(th.raise(fe, "attempt to resume a terminated fiber")),
            _ => {}
        }
    }
    let e = raise_args_exc(th, a)?;
    if cur {
        return Err(raise_value(th, e));
    }
    set(s, "__fraise", e);
    coro_resume(th, s, Value::NIL)
}
/// Fiber.yield: returns the next resume's value, or raises what Fiber#raise sent.
fn f_yield(th: &mut Thread, a: &[Value]) -> R {
    let me = coro_current();
    if !me.is_nil() && iv(me, "__transferred").truthy() {
        return Err(th.raise(fiber_error_cls(), "attempt to yield on a not resumed fiber"));
    }
    let r = coro_yield(th, pack(a))?;
    let c = coro_current();
    if !c.is_nil() && iv(c, "__fkill").truthy() {
        th.head.pending = kill_token();
        return Err(Exc);
    }
    if !c.is_nil() {
        let e = iv(c, "__fraise");
        if e.truthy() {
            set(c, "__fraise", Value::NIL);
            return Err(raise_value(th, e));
        }
    }
    Ok(r)
}
fn root_fiber() -> Value {
    gvar_raw("$%root_fiber")
}
pub fn init() {
    let c = &vm().c;
    let tc = c.thread;
    let fc = define_class_under(c.object, "fatal", c.exception);
    FATAL.store(fc.0, std::sync::atomic::Ordering::Relaxed);
    let main = thread_obj(tc);
    MAIN.store(main.0, std::sync::atomic::Ordering::Relaxed);
    vm().roots.push(main);
    def_s(tc, "new", -1, t_new);
    def_s(tc, "start", -1, t_new);
    def_s(tc, "fork", -1, t_new);
    def_s(tc, "current", 0, |_, _, _, _| Ok(current()));
    // Thread.each_caller_location(start = 1, length = nil) { |loc| } (3.2+): yields the
    // caller's Thread::Backtrace::Location objects; returns nil.
    def_s(tc, "each_caller_location", -1, |th, _, a, b| {
        if !b.truthy() {
            return Err(th.raise(vm().c.local_jump_error, "no block given"));
        }
        let start = match a.first() { Some(&v) if !v.is_nil() => expect_int(th, v)?.max(0) as usize, _ => 1 };
        let n = match a.get(1) { Some(&v) if !v.is_nil() => expect_int(th, v)?.max(0) as usize, _ => usize::MAX };
        // streamed: a block that returns early builds only the lines it saw
        let mut left = n;
        let thp: *mut Thread = th;
        jdruby_runtime::exc::backtrace_each(unsafe { &*thp }, 1 + start, |l| {
            if left == 0 {
                return Ok(false);
            }
            left -= 1;
            let th = unsafe { &mut *thp };
            yield1(th, b, crate::kernel::location_new(&l))?;
            Ok(left > 0)
        })?;
        Ok(Value::NIL)
    });
    def_s(tc, "main", 0, |_, _, _, _| Ok(main_thread_obj()));
    def_s(tc, "pass", 0, |th, _, _, _| { sched_pass(th)?; Ok(Value::NIL) });
    def_s(tc, "stop", 0, |th, _, _, _| { sleep_for(th, None)?; Ok(Value::NIL) });
    def_s(tc, "list", 0, t_list);
    def_s(tc, "abort_on_exception", 0, |_, c, _, _| Ok(bool_v(ivar_get(c, intern("__abort_all")).truthy())));
    def_s(tc, "abort_on_exception=", 1, |_, c, a, _| { ivar_set_raw(c, intern("__abort_all"), a[0]); Ok(a[0]) });
    def_s(tc, "report_on_exception", 0, |_, c, _, _| { let v = ivar_get(c, intern("__report_all")); Ok(bool_v(v.is_nil() || v.truthy())) });
    def_s(tc, "report_on_exception=", 1, |_, c, a, _| { ivar_set_raw(c, intern("__report_all"), a[0]); Ok(a[0]) });
    // compat11: Thread.ignore_deadlock accessor; Thread.allocate raises (rb_undef_alloc_func)
    def_s(tc, "ignore_deadlock", 0, |_, c, _, _| Ok(bool_v(ivar_get(c, intern("__ignore_deadlock")).truthy())));
    def_s(tc, "ignore_deadlock=", 1, |_, c, a, _| { ivar_set_raw(c, intern("__ignore_deadlock"), a[0]); Ok(a[0]) });
    def_s(tc, "allocate", 0, |th, c, _, _| Err(th.type_error(format!("allocator undefined for {}", class_name(c)))));
    def_s(tc, "handle_interrupt", -1, |th, _, _, b| call_proc(th, b, &[], Value::NIL));
    def_s(tc, "pending_interrupt?", -1, |_, _, _, _| Ok(Value::FALSE));
    def(tc, "join", -1, t_join);
    def(tc, "value", 0, t_value);
    def(tc, "alive?", 0, |th, s, _, _| { spin_yield(th, s)?; let st = t_status_v(s); Ok(bool_v(st.truthy())) });
    def(tc, "stop?", 0, |_, s, _, _| { let st = t_status_v(s); Ok(bool_v(!st.truthy() || (is_string(st) && str_lossy(st) == "sleep"))) });
    def(tc, "status", 0, |th, s, _, _| { spin_yield(th, s)?; Ok(t_status_v(s)) });
    def(tc, "[]", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; Ok(hash_get(th, tlocals(s), k)?.unwrap_or(Value::NIL)) });
    def(tc, "[]=", 2, |th, s, a, _| { let k = tl_key(th, a[0])?; tl_frozen(th, s)?; hash_set(th, tlocals(s), k, a[1])?; Ok(a[1]) });
    def(tc, "fetch", -1, |th, s, a, b| { if a.is_empty() || a.len() > 2 { return Err(raise_argc(th, a.len(), 1, 2isize)); } let k = tl_key(th, a[0])?; match hash_get(th, tlocals(s), k)? { Some(v) => Ok(v), None if b.truthy() => { if a.len() > 1 { crate::kernel::warn_at_caller(th, "block supersedes default value argument", false)?; } yield1(th, b, k) } None if a.len() > 1 => Ok(a[1]), None => { let e = exc_new(vm().c.key_error, &format!("key not found: {}", inspect_str(th, k)?)); Err(raise_value(th, e)) } } });
    def(tc, "key?", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; Ok(bool_v(hash_get(th, tlocals(s), k)?.is_some())) });
    def(tc, "keys", 0, |th, s, _, _| call_str(th, tlocals(s), "keys", &[]));
    def(tc, "thread_variable_get", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(Value::NIL); } Ok(hash_get(th, h, k)?.unwrap_or(Value::NIL)) });
    def(tc, "thread_variable_set", 2, |th, s, a, _| { let k = tl_key(th, a[0])?; tl_frozen(th, s)?; let mut h = iv(s, "__tvars"); if !is_hash(h) { h = hash_new(); set(s, "__tvars", h); } hash_set(th, h, k, a[1])?; Ok(a[1]) });
    def(tc, "thread_variable?", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(Value::FALSE); } Ok(bool_v(hash_get(th, h, k)?.is_some())) });
    def(tc, "thread_variables", 0, |th, s, _, _| { let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(ary_new(vec![])); } call_str(th, h, "keys", &[]) });
    def(tc, "name", 0, |_, s, _, _| Ok(iv(s, "__name")));
    def(tc, "name=", 1, |th, s, a, _| {
        // rb_thread_setname: nil or a String (#to_str), no NUL byte
        let mut a = [a[0]];
        if !a[0].is_nil() {
            if !is_string(a[0]) {
                a[0] = expect_str(th, a[0])?;
            }
            if str_bytes(a[0]).contains(&0) {
                return Err(th.arg_error("string contains null byte"));
            }
        }
        set(s, "__name", a[0]);
        // the OS thread name (/proc/self/task/*/comm) while this thread runs (compat6)
        let b: Vec<u8> = if is_string(a[0]) { str_bytes(a[0]).to_vec() } else { vec![] };
        // (not for the main thread: CRuby leaves the process's main OS thread name alone)
        if !ctx_of(s).is_nil() {
            jdruby_runtime::sched::sched_set_os_name(ctx_of(s), &b);
        }
        Ok(a[0])
    });
    def(tc, "report_on_exception", 0, |_, s, _, _| { let v = iv(s, "__report"); Ok(bool_v(v.is_nil() || v.truthy())) });
    def(tc, "report_on_exception=", 1, |_, s, a, _| { set(s, "__report", a[0]); Ok(a[0]) });
    def(tc, "abort_on_exception", 0, |_, s, _, _| Ok(bool_v(iv(s, "__abort").truthy())));
    def(tc, "abort_on_exception=", 1, |_, s, a, _| { set(s, "__abort", a[0]); Ok(a[0]) });
    def(tc, "kill", 0, t_kill);
    def(tc, "exit", 0, t_kill);
    def(tc, "terminate", 0, t_kill);
    // Thread.exit / Thread.kill(thread) (puma ThreadPool#trim_thread)
    def_s(tc, "exit", 0, |th, _, _, b| { let t = current(); t_kill(th, t, &[], b) });
    def_s(tc, "kill", 1, |th, _, a, b| t_kill(th, a[0], &[], b));
    def(tc, "raise", -1, t_raise);
    def(tc, "wakeup", 0, |_, s, _, _| { set(s, "__wakeup", Value::TRUE); Ok(s) });
    def(tc, "run", 0, |th, s, _, _| { set(s, "__wakeup", Value::TRUE); sched_pass(th)?; Ok(s) });
    // the priority is kept (clamped to -3..3, RUBY_THREAD_PRIORITY_MIN/MAX) but not used
    def(tc, "priority", 0, |_, s, _, _| { let v = iv(s, "__prio"); Ok(if v.is_nil() { Value::fixnum(0) } else { v }) });
    def(tc, "priority=", 1, |th, s, a, _| {
        if !is_integer(a[0]) {
            return Err(th.type_error(format!("no implicit conversion of {} into Integer", class_name(obj_class(a[0])))));
        }
        let p = expect_int(th, a[0])?.clamp(-3, 3);
        set(s, "__prio", Value::fixnum(p));
        Ok(a[0])
    });
    // ThreadGroup: membership is an ivar of the thread; Default holds the rest
    let tg = define_class("ThreadGroup", vm().c.object);
    let tg_default = new_object(tg);
    const_set(tg, intern("Default"), tg_default);
    def(tc, "group", 0, |_, s, _, _| { let g = iv(s, "__group"); Ok(if g.is_nil() { const_get_own(const_get_own(vm().c.object, intern("ThreadGroup")).unwrap(), intern("Default")).unwrap_or(Value::NIL) } else { g }) });
    def(tg, "add", 1, |_, s, a, _| { set(a[0], "__group", s); Ok(s) });
    def(tg, "enclosed?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__enclosed").truthy())));
    def(tg, "enclose", 0, |_, s, _, _| { set(s, "__enclosed", Value::TRUE); Ok(s) });
    def(tg, "list", 0, |th, s, _, _| { let all = call(th, vm().c.thread, intern("list"), &[])?; let out = ary_new(vec![]); for t in ary_ref(all).to_vec() { let g = call(th, t, intern("group"), &[])?; if g == s { ary_push(out, t); } } Ok(out) });
    // Thread#backtrace / #backtrace_locations(start = 0, length = nil | range) (CRuby
    // rb_thread_backtrace_m / _locations_m; for the current thread the first entry is the
    // call itself) (compat7: core/thread/backtrace{,_locations}_spec)
    fn thread_bt(th: &mut Thread, s: Value, a: &[Value], locs: bool) -> R {
        let lines: Vec<String> = if s == current() {
            jdruby_runtime::exc::backtrace(th, 0)
        } else if s == main_thread_obj() {
            vec![]
        } else {
            let ctx = ctx_of(s);
            if ctx.is_nil() || !t_status_v(s).truthy() {
                return Ok(Value::NIL);
            }
            jdruby_runtime::exc::backtrace_from(jdruby_runtime::fiber::coro_saved_frame(ctx), 0)
        };
        let r = if a.is_empty() { Some((0, usize::MAX)) } else { crate::kernel::caller_range(th, a, lines.len())? };
        let Some((start, n)) = r else { return Ok(Value::NIL) };
        if start > lines.len() {
            return Ok(Value::NIL);
        }
        let _g = root_scope();
        let out = root(ary_new(vec![]));
        for l in lines.iter().skip(start).take(n) {
            let v = if locs { crate::kernel::location_new(l) } else { str_from(l) };
            ary_push(out, v);
        }
        Ok(out)
    }
    def(tc, "backtrace", -1, |th, s, a, _| thread_bt(th, s, a, false));
    def(tc, "backtrace_locations", -1, |th, s, a, _| thread_bt(th, s, a, true));
    def(tc, "native_thread_id", 0, |_, s, _, _| Ok(fix(if s == main_thread_obj() { std::process::id() as i64 } else { 0 })));
    def(tc, "inspect", 0, |_, s, _, _| { let x = t_inspect_str(s); let e = if x.is_ascii() { ENC_BINARY } else { ENC_UTF8 }; Ok(str_from_vec(x.into_bytes(), e)) });
    def(tc, "to_s", 0, |_, s, _, _| { let x = t_inspect_str(s); let e = if x.is_ascii() { ENC_BINARY } else { ENC_UTF8 }; Ok(str_from_vec(x.into_bytes(), e)) });
    // Mutex
    let mc = define_class_under(tc, "Mutex", c.object);
    const_set(c.object, intern("Mutex"), mc);
    def(mc, "lock", 0, |th, s, _, _| mutex_lock(th, s));
    def(mc, "unlock", 0, |th, s, _, _| mutex_unlock(th, s));
    def(mc, "try_lock", 0, |_, s, _, _| { if iv(s, "__owner").truthy() { return Ok(Value::FALSE); } set(s, "__owner", current()); set(s, "__ofib", coro_current()); Ok(Value::TRUE) });
    def(mc, "locked?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__owner").truthy())));
    def(mc, "owned?", 0, |_, s, _, _| Ok(bool_v(mutex_mine(s))));
    def(mc, "synchronize", 0, |th, s, _, b| {
        if b.is_nil() {
            return Err(th.raise(vm().c.thread_error, "must be called with a block"));
        }
        mutex_lock(th, s)?;
        let r = call_proc(th, b, &[], Value::NIL);
        if mutex_mine(s) {
            // keep a pending exception of the block across the unlock (it may call
            // a scheduler's #unblock)
            let p = th.head.pending;
            mutex_unlock(th, s)?;
            th.head.pending = p;
        }
        r
    });
    def(mc, "sleep", -1, |th, s, a, _| {
        let t0 = Instant::now();
        // the duration is checked first, also on an unlocked mutex (rb_mutex_sleep)
        let d = match a.first() {
            Some(&v) if !v.is_nil() => {
                let f = expect_f64(th, v)?;
                if f < 0.0 {
                    return Err(th.arg_error("time interval must not be negative"));
                }
                Some(Duration::from_secs_f64(f))
            }
            _ => None,
        };
        mutex_unlock(th, s)?;
        let r = sleep_for(th, d);
        mutex_lock(th, s)?;
        r?;
        Ok(fix(t0.elapsed().as_secs_f64().round() as i64))
    });
    // Monitor: the native half of monitor.rb (CRuby's monitor.so): a reentrant
    // lock (owner thread + count). monitor.rb adds MonitorMixin on top.
    let mon = define_class("Monitor", c.object);
    fn mon_enter(th: &mut Thread, s: Value) -> R {
        let cur = current();
        let owner = iv(s, "__owner");
        if owner == cur {
            let n = iv(s, "__count");
            set(s, "__count", fix(if n.is_fixnum() { n.as_fixnum() } else { 0 } + 1));
            return Ok(Value::NIL);
        }
        if owner.truthy() {
            sched_wait(th, &mut || !iv(s, "__owner").truthy(), None)?;
        }
        set(s, "__owner", cur);
        set(s, "__count", fix(1));
        Ok(Value::NIL)
    }
    fn mon_check(th: &mut Thread, s: Value) -> R {
        if iv(s, "__owner") != current() {
            return Err(th.raise(vm().c.thread_error, "current thread not owner"));
        }
        Ok(Value::NIL)
    }
    fn mon_exit(th: &mut Thread, s: Value) -> R {
        mon_check(th, s)?;
        let n = iv(s, "__count").as_fixnum() - 1;
        set(s, "__count", fix(n));
        if n <= 0 {
            set(s, "__owner", Value::NIL);
        }
        Ok(Value::NIL)
    }
    for n in ["enter", "mon_enter"] {
        def(mon, n, 0, |th, s, _, _| mon_enter(th, s));
    }
    for n in ["exit", "mon_exit"] {
        def(mon, n, 0, |th, s, _, _| mon_exit(th, s));
    }
    for n in ["try_enter", "try_mon_enter", "mon_try_enter"] {
        def(mon, n, 0, |th, s, _, _| { let o = iv(s, "__owner"); if o.truthy() && o != current() { return Ok(Value::FALSE); } mon_enter(th, s)?; Ok(Value::TRUE) });
    }
    for n in ["synchronize", "mon_synchronize"] {
        def(mon, n, 0, |th, s, _, b| {
            mon_enter(th, s)?;
            let r = if b.is_nil() { Err(th.raise(vm().c.local_jump_error, "no block given (yield)")) } else { call_proc(th, b, &[], Value::NIL) };
            // like monitor.c's rb_ensure(monitor_sync_body, monitor_exit): exiting a monitor
            // the block already released raises ThreadError
            match r {
                Ok(v) => {
                    mon_exit(th, s)?;
                    Ok(v)
                }
                Err(e) => {
                    if iv(s, "__owner") == current() {
                        mon_exit(th, s)?;
                    }
                    Err(e)
                }
            }
        });
    }
    def(mon, "mon_locked?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__owner").truthy())));
    def(mon, "mon_owned?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__owner") == current())));
    def(mon, "mon_check_owner", 0, |th, s, _, _| mon_check(th, s));
    def(mon, "wait_for_cond", 2, |th, s, a, _| {
        // releases the monitor (all levels) while waiting on the condition variable
        let count = iv(s, "__count");
        let dl = deadline_of(th, Some(a[1]))?;
        let cond = a[0];
        let _g = root_scope();
        let token = root(ary_new(vec![Value::FALSE]));
        let mut w = iv(cond, "__waiters");
        if !is_array(w) {
            w = ary_new(vec![]);
            set(cond, "__waiters", w);
        }
        ary_push(w, token);
        set(s, "__owner", Value::NIL);
        let r = sched_wait(th, &mut || ary_ref(token)[0].truthy(), dl);
        let w = iv(cond, "__waiters");
        if let Some(p) = ary_ref(w).iter().position(|&x| x == token) {
            ary(w).remove(p);
        }
        sched_wait(th, &mut || !iv(s, "__owner").truthy(), None)?;
        set(s, "__owner", current());
        set(s, "__count", count);
        r.map(|ok| bool_v(ok))
    });
    vm().builtin_features.insert("monitor.so".into(), |_| Ok(()));
    // Queue / SizedQueue
    let qc = define_class_under(tc, "Queue", c.object);
    const_set(c.object, intern("Queue"), qc);
    include_module(main_thread(), qc, c.enumerable).ok();
    def_private(qc, "initialize", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        if let Some(&v) = a.first() {
            // rb_queue_initialize: rb_convert_type(initial, T_ARRAY, "Array", "to_a")
            let arr = if is_array(v) {
                v
            } else {
                let cn = class_name(obj_class(v));
                if !respond_to(v, intern("to_a"), true) {
                    return Err(th.type_error(format!("can't convert {} into Array", cn)));
                }
                let r = call_str(th, v, "to_a", &[])?;
                if !is_array(r) {
                    let rn = class_name(obj_class(r));
                    return Err(th.type_error(format!("can't convert {} to Array ({}#to_a gives {})", cn, cn, rn)));
                }
                r
            };
            set(s, "__q", ary_new(ary_ref(arr).clone()));
        }
        Ok(Value::NIL)
    });
    for (n, ar, f) in [
        ("push", -1, q_push as RFn),
        ("<<", -1, q_push),
        ("enq", -1, q_push),
        ("pop", -1, q_pop),
        ("shift", -1, q_pop),
        ("deq", -1, q_pop),
        ("size", 0, |_, s, _, _| Ok(usz(ary_ref(q_items(s)).len()))),
        ("length", 0, |_, s, _, _| Ok(usz(ary_ref(q_items(s)).len()))),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(ary_ref(q_items(s)).is_empty()))),
        ("clear", 0, |_, s, _, _| { ary(q_items(s)).clear(); Ok(s) }),
        ("close", 0, |_, s, _, _| { set(s, "__closed", Value::TRUE); Ok(s) }),
        ("closed?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__closed").truthy()))),
        ("num_waiting", 0, |_, s, _, _| Ok(fix(q_waiting(s, 0)))),
        ("freeze", 0, |th, s, _, _| { let n = class_name(obj_class(s)); Err(th.type_error(format!("cannot freeze #<{}:0x{:016x}>", n, s.0))) }),
    ] {
        def(qc, n, ar, f);
    }
    let sq = define_class_under(tc, "SizedQueue", qc);
    const_set(c.object, intern("SizedQueue"), sq);
    def_private(sq, "initialize", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; if n <= 0 { return Err(th.arg_error("queue size must be positive")); } set(s, "__max", fix(n)); Ok(Value::NIL) });
    def(sq, "max", 0, |_, s, _, _| Ok(iv(s, "__max")));
    def(sq, "max=", 1, |th, s, a, _| {
        let n = expect_int(th, a[0])?;
        if n <= 0 {
            return Err(th.arg_error("queue size must be positive"));
        }
        set(s, "__max", fix(n));
        Ok(a[0])
    });
    let cv = define_class_under(tc, "ConditionVariable", c.object);
    const_set(c.object, intern("ConditionVariable"), cv);
    def(cv, "wait", -1, cv_wait);
    def(cv, "signal", 0, |_, s, _, _| { cv_signal(s, false); Ok(s) });
    def(cv, "broadcast", 0, |_, s, _, _| { cv_signal(s, true); Ok(s) });
    vm().builtin_features.insert("thread".into(), |_| Ok(()));
    // Fiber
    let fib = define_class("Fiber", c.object);
    if const_get_own(c.object, intern("FiberError")).is_none() {
        define_class("FiberError", c.standard_error);
    }
    gvar_define("$%root_fiber", new_object(fib), None, None);
    undef_method(singleton_class_of(fib).unwrap(), intern("allocate"));
    def_s(fib, "new", -1, f_new);
    def_s(fib, "yield", -1, |th, _, a, _| f_yield(th, a));
    def(fib, "raise", -1, f_raise);
    def(fib, "kill", 0, f_kill);
    def_s(fib, "current", 0, |_, _, _, _| Ok(fiber_current()));
    def_s(fib, "[]", 1, |th, _, a, _| { let k = storage_key(th, a[0])?; let h = fiber_storage(); Ok(hash_get(th, h, k)?.unwrap_or(Value::NIL)) });
    def_s(fib, "[]=", 2, |th, _, a, _| {
        let k = storage_key(th, a[0])?;
        let h = fiber_storage();
        if a[1].is_nil() {
            call_str(th, h, "delete", &[k])?;
        } else {
            hash_set(th, h, k, a[1])?;
        }
        Ok(a[1])
    });
    def_s(fib, "current_scheduler", 0, |_, _, _, _| Ok(current_scheduler()));
    def_s(fib, "scheduler", 0, |_, _, _, _| Ok(iv(current(), "__scheduler")));
    def_s(fib, "blocking?", 0, |_, _, _, _| Ok(if fiber_blocking(fiber_current()) { fix(1) } else { Value::FALSE }));
    def_s(fib, "set_scheduler", 1, |th, _, a, _| set_scheduler(th, a[0]));
    unsafe {
        jdruby_runtime::sched::FIBER_BLOCK_HOOK = Some(fiber_block_hook);
        jdruby_runtime::sched::FIBER_IO_HOOK = Some(fiber_io_hook);
    }
    def_s(fib, "schedule", -1, |th, _, a, b| {
        let s = iv(current(), "__scheduler");
        if s.is_nil() {
            return Err(th.raise(vm().c.runtime_error, "No scheduler is available!"));
        }
        let kw = th.kw;
        th.kw = kw;
        call_blk(th, s, intern("fiber"), a, b)
    });
    // Fiber.blocking { |fiber| }: the block runs as if the current fiber were blocking
    def_s(fib, "blocking", 0, |th, _, _, b| {
        let f = fiber_current();
        if fiber_blocking(f) {
            return yield1(th, b, f);
        }
        let d = iv(f, "__blkdepth");
        set(f, "__blkdepth", fix(if d.is_fixnum() { d.as_fixnum() } else { 0 } + 1));
        let r = yield1(th, b, f);
        let d = iv(f, "__blkdepth");
        set(f, "__blkdepth", fix((if d.is_fixnum() { d.as_fixnum() } else { 1 } - 1).max(0)));
        r
    });
    def(fib, "resume", -1, |th, s, a, _| {
        if s == root_fiber() {
            return Err(th.raise(const_get_own(vm().c.object, intern("FiberError")).unwrap(), "attempt to resume the current fiber"));
        }
        if iv(s, "__transferred").truthy() && coro_state(s) != Some(CoroState::Done) {
            return Err(th.raise(const_get_own(vm().c.object, intern("FiberError")).unwrap(), "attempt to resume a transferring fiber"));
        }
        let arg = if coro_state(s) == Some(CoroState::Created) { ary_new(a.to_vec()) } else { pack(a) };
        let r = coro_resume(th, s, arg)?;
        transfer_loop(th, r)
    });
    def(fib, "transfer", -1, f_transfer);
    def(fib, "alive?", 0, |_, s, _, _| Ok(bool_v(s == root_fiber() || coro_alive(s))));
    def(fib, "blocking?", 0, |_, s, _, _| Ok(bool_v(fiber_blocking(s))));
    def(fib, "storage", 0, |th, s, _, _| {
        if s != fiber_current() {
            return Err(th.arg_error("Fiber storage can only be accessed from the Fiber it belongs to"));
        }
        Ok(fiber_storage())
    });
    def(fib, "storage=", 1, |th, s, a, _| {
        if s != fiber_current() {
            return Err(th.arg_error("Fiber storage can only be accessed from the Fiber it belongs to"));
        }
        if crate::kernel::warning_enabled("experimental") {
            crate::kernel::warn_at_caller(th, "Fiber#storage= is experimental and may be removed in the future!", false)?;
        }
        check_storage(th, a[0])?;
        let h = if a[0].is_nil() { hash_new() } else { a[0] };
        fiber_storage_replace(h);
        Ok(a[0])
    });
    // a root fiber (main thread's or a Thread's, no coroutine of its own) is "resumed"
    def(fib, "inspect", 0, |_, s, _, _| {
        let st = if s == root_fiber() || coro_payload(s).is_none() { "resumed" } else { match coro_state(s) { Some(CoroState::Created) => "created", Some(CoroState::Running) => "resumed", Some(CoroState::Suspended) => "suspended", _ => "terminated" } };
        let loc = iv(s, "__floc");
        let loc = if is_string(loc) { format!(" {}", str_lossy(loc)) } else { String::new() };
        Ok(str_from(format!("#<Fiber:0x{:016x}{} ({})>", s.0, loc, st)))
    });
    vm().builtin_features.insert("fiber".into(), |_| Ok(()));
}
/// The running Fiber object (a Thread's root fiber when no Fiber.new fiber runs).
pub fn fiber_current() -> Value {
    let c = coro_current();
    let fc = const_get_own(vm().c.object, intern("Fiber")).unwrap();
    if !(c.is_nil() || is_a(c, vm().c.object) && !is_a(c, fc)) {
        return c;
    }
    // each Thread has its own root fiber (IsolatedExecutionState :fiber in a new Thread)
    let t = current();
    if t == main_thread_obj() {
        return root_fiber();
    }
    let mut r = iv(t, "__root_fiber");
    if r.is_nil() {
        r = new_object(fc);
        set(t, "__root_fiber", r);
    }
    r
}
/// Root fibers and Fiber.new(blocking: true) are blocking; so is any fiber inside
/// Fiber.blocking { }. Only non-blocking fibers use the scheduler.
fn fiber_blocking(f: Value) -> bool {
    if f == root_fiber() || coro_payload(f).is_none() || iv(f, "__blocking").truthy() {
        return true;
    }
    let d = iv(f, "__blkdepth");
    d.is_fixnum() && d.as_fixnum() > 0
}
/// Fiber.current_scheduler: the thread's scheduler while a non-blocking fiber runs.
pub fn current_scheduler() -> Value {
    let s = iv(current(), "__scheduler");
    if s.is_nil() || fiber_blocking(fiber_current()) {
        return Value::NIL;
    }
    s
}
/// Fiber.set_scheduler: validates the hooks, closes the previous scheduler
/// (#scheduler_close, else #close) and installs the new one for this thread. The main
/// thread's scheduler is closed at exit, before at_exit handlers registered earlier.
fn set_scheduler(th: &mut Thread, s: Value) -> R {
    if !s.is_nil() {
        for m in ["block", "unblock", "kernel_sleep", "io_wait"] {
            if !respond_to(s, intern(m), true) {
                return Err(th.arg_error(format!("Scheduler must implement #{}", m)));
            }
        }
    }
    // CRuby 4.0 rb_fiber_scheduler_set
    if !s.is_nil() && !respond_to(s, intern("fiber_interrupt"), true) {
        crate::kernel::warn_at_caller(th, "Scheduler should implement #fiber_interrupt", false)?;
    }
    let t = current();
    scheduler_close(th, t)?;
    set(t, "__scheduler", s);
    if !s.is_nil() && t == main_thread_obj() && scheduler_exit_hook().is_nil() {
        let top = vm().main_obj;
        let pr = call_str(th, top, "eval", &[str_from("proc { Fiber.set_scheduler(nil) if Fiber.scheduler }")])?;
        crate::kernel::pin_at_exit(pr);
        SCHED_HOOK.store(pr.0, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(s)
}
/// jdruby_runtime::FIBER_BLOCK_HOOK: Mutex/Thread#join/ConditionVariable/IO waits of a
/// non-blocking fiber go through scheduler.block(nil, timeout) (CRuby
/// rb_fiber_scheduler_block); the wait re-checks its condition after each return.
fn fiber_block_hook(th: &mut Thread, dl: Option<Instant>) -> Option<R<()>> {
    let sch = current_scheduler();
    if sch.is_nil() {
        return None;
    }
    let t = match dl {
        Some(d) => float_new(d.saturating_duration_since(Instant::now()).as_secs_f64()),
        None => Value::NIL,
    };
    Some(call_str(th, sch, "block", &[Value::NIL, t]).map(|_| ()))
}
/// jdruby_runtime::FIBER_IO_HOOK: scheduler.io_wait(io, events, timeout) for an fd wait
/// of a non-blocking fiber (poll bits <-> IO::READABLE 1 / PRIORITY 2 / WRITABLE 4).
fn fiber_io_hook(th: &mut Thread, fd: i32, ev: i16, dl: Option<Instant>) -> Option<R<i16>> {
    let sch = current_scheduler();
    if sch.is_nil() {
        return None;
    }
    let r = (|| -> R<i16> {
        let mode = str_from(if ev & 0x4 != 0 { "w" } else { "r" });
        let io = call(th, vm().c.io, intern("for_fd"), &[fix(fd as i64), mode])?;
        call_str(th, io, "autoclose=", &[Value::FALSE])?;
        let mut want = 0i64;
        if ev & 0x1 != 0 { want |= 1; }
        if ev & 0x2 != 0 { want |= 2; }
        if ev & 0x4 != 0 { want |= 4; }
        let t = match dl {
            Some(d) => float_new(d.saturating_duration_since(Instant::now()).as_secs_f64()),
            None => Value::NIL,
        };
        let got = call_str(th, sch, "io_wait", &[io, fix(want), t])?;
        if !got.is_fixnum() {
            return Ok(if got.truthy() { ev } else { 0 });
        }
        let g = got.as_fixnum();
        let mut rev = 0i16;
        if g & 1 != 0 { rev |= 0x1; }
        if g & 2 != 0 { rev |= 0x2; }
        if g & 4 != 0 { rev |= 0x4; }
        Ok(rev)
    })();
    Some(r)
}
static SCHED_HOOK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(Value::NIL.0);
/// The at_exit proc that closes the main thread's Fiber scheduler (nil if none yet).
pub fn scheduler_exit_hook() -> Value {
    Value(SCHED_HOOK.load(std::sync::atomic::Ordering::Relaxed))
}
/// Close thread `t`'s scheduler (if any) and unset it.
pub fn scheduler_close(th: &mut Thread, t: Value) -> R<()> {
    let old = iv(t, "__scheduler");
    if old.is_nil() {
        return Ok(());
    }
    // the close hook runs with the scheduler still visible (CRuby closes, then clears)
    let r = if respond_to(old, intern("scheduler_close"), true) {
        call_str(th, old, "scheduler_close", &[]).map(|_| ())
    } else if respond_to(old, intern("close"), true) {
        call_str(th, old, "close", &[]).map(|_| ())
    } else {
        Ok(())
    };
    set(t, "__scheduler", Value::NIL);
    r
}
/// The current non-thread Fiber (Fiber.new / Enumerator#next), if one is running.
fn inner_fiber() -> Option<Value> {
    let c = coro_current();
    if c.is_nil() || coro_payload(c).is_none() || sched_current() == c {
        return None;
    }
    Some(c)
}
/// Thread#[] storage: fiber-local, as in CRuby. For the current thread inside a Fiber
/// it is that fiber's own Hash; otherwise the thread's (root fiber's) Hash.
/// Thread#[] / #thread_variable_get & co key: a Symbol, a String or a #to_str object
/// (interned); anything else is a TypeError (rb_to_symbol: "123 is not a symbol nor a string")
fn tl_key(th: &mut Thread, v: Value) -> R<Value> {
    if is_symbol(v) {
        return Ok(v);
    }
    if is_string(v) {
        return Ok(intern(&str_lossy(v)));
    }
    if v.is_heap() && respond_to(v, intern("to_str"), true) {
        let s = expect_str(th, v)?;
        return Ok(intern(&str_lossy(s)));
    }
    let i = inspect_str(th, v)?;
    Err(th.type_error(format!("{} is not a symbol nor a string", i)))
}
/// Setting a fiber/thread local on a frozen Thread: FrozenError (rb_thread_local_aset)
fn tl_frozen(th: &mut Thread, t: Value) -> R<()> {
    if is_frozen(t) {
        let e = exc_new(vm().c.frozen_error, "can't modify frozen thread locals");
        return Err(raise_value(th, e));
    }
    Ok(())
}
fn tlocals(t: Value) -> Value {
    if t == current() {
        if let Some(c) = inner_fiber() {
            let mut h = iv(c, "__flocals");
            if !is_hash(h) {
                h = hash_new();
                set(c, "__flocals", h);
            }
            return h;
        }
    }
    iv(t, "__locals")
}
/// A new Fiber's storage: a copy of the creating fiber's (Fiber.new storage: true, the
/// default), or the given Hash.
/// Fiber storage keys (CRuby fiber_storage_validate_key / rb_to_symbol): a Symbol, or a
/// String / #to_str converted to a Symbol; anything else TypeError (compat7).
fn storage_key(th: &mut Thread, k: Value) -> R {
    if is_symbol(k) {
        return Ok(k);
    }
    if !is_string(k) && !respond_to(k, intern("to_str"), true) {
        let i = call_str(th, k, "inspect", &[])?;
        return Err(th.type_error(format!("{} is not a symbol nor a string", str_lossy(i))));
    }
    let s = expect_str(th, k)?;
    Ok(intern(&str_lossy(s)))
}
/// CRuby fiber_storage_validate: nil, or an unfrozen Hash with Symbol keys.
fn check_storage(th: &mut Thread, v: Value) -> R<()> {
    if v.is_nil() {
        return Ok(());
    }
    if !is_hash(v) {
        return Err(th.type_error("storage must be a hash"));
    }
    if is_frozen(v) {
        return Err(th.raise(vm().c.frozen_error, "storage must not be frozen"));
    }
    let keys = call_str(th, v, "keys", &[])?;
    for &k in ary_ref(keys).iter() {
        if !is_symbol(k) {
            let cn = class_name(obj_class(k));
            return Err(th.type_error(format!("wrong argument type {} (expected Symbol)", cn)));
        }
    }
    Ok(())
}
pub fn fiber_inherit_storage(th: &mut Thread, f: Value, given: Option<Value>) -> R<()> {
    if let Some(g) = given.filter(|&g| g != Value::TRUE && g != Value::FALSE) {
        check_storage(th, g)?;
    }
    let h = match given {
        Some(h) if is_hash(h) => h,
        Some(v) if v.is_nil() || v == Value::FALSE => return Ok(()),
        _ => {
            let cur = fiber_storage();
            if hash_len(cur) == 0 {
                return Ok(());
            }
            call_str(th, cur, "dup", &[])?
        }
    };
    set(f, "__fstore", h);
    Ok(())
}
/// Fiber#storage=: the running fiber's storage becomes `h` (same places as fiber_storage).
fn fiber_storage_replace(h: Value) {
    let c = coro_current();
    if c.is_nil() || coro_payload(c).is_none() {
        gvar_define("$%root_fiber_storage", h, None, None);
    } else if sched_current() == c {
        set(current(), "__fstore", h);
    } else {
        set(c, "__fstore", h);
    }
}
/// Fiber storage (Fiber[] / Fiber[]=): one Hash per coroutine (root: a global).
fn fiber_storage() -> Value {
    let c = coro_current();
    if c.is_nil() || coro_payload(c).is_none() {
        let mut h = gvar_raw("$%root_fiber_storage");
        if !is_hash(h) {
            h = hash_new();
            gvar_define("$%root_fiber_storage", h, None, None);
        }
        return h;
    }
    if sched_current() == c {
        // a green thread's own slot holds its Thread; keep storage in the Thread
        let t = current();
        let mut h = iv(t, "__fstore");
        if !is_hash(h) {
            h = hash_new();
            set(t, "__fstore", h);
        }
        return h;
    }
    let mut h = iv(c, "__fstore");
    if !is_hash(h) {
        h = hash_new();
        set(c, "__fstore", h);
    }
    h
}
