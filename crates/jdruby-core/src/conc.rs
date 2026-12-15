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
    let r = call_proc(th, b, &args, Value::NIL);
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
    let data = root(ary_new(vec![t, b, ary_new(a.to_vec())]));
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
fn t_status_v(t: Value) -> Value {
    if t == main_thread_obj() {
        return str_from("run");
    }
    if t == current() {
        return str_from("run");
    }
    let ctx = ctx_of(t);
    if ctx.is_nil() {
        return Value::FALSE;
    }
    sched_status(ctx)
}
fn t_inspect_str(t: Value) -> String {
    let st = t_status_v(t);
    let s = if st.is_nil() || st == Value::FALSE { "dead".to_string() } else { str_lossy(st) };
    let name = iv(t, "__name");
    let n = if is_string(name) { format!("@{} ", str_lossy(name)) } else { String::new() };
    format!("#<Thread:0x{:016x} {}{}>", t.0, n, s)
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
    let (mut a, kw) = kwargs(th, a);
    let cause = kw_get(th, kw, "cause")?;
    if let Some(h) = kw {
        let rest = call(th, h, intern("dup"), &[])?;
        call(th, rest, intern("delete"), &[intern("cause")])?;
        if hash_len(rest) > 0 {
            a.push(rest);
        }
    }
    let e = crate::kernel::make_exception(th, &a)?;
    let e = if a.is_empty() && !is_exception(e) { exc_new(vm().c.runtime_error, "unhandled exception") } else { e };
    if let Some(c) = cause {
        if is_exception(e) {
            ivar_set_raw(e, sym::IV_CAUSE, c);
        }
    }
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
        Some(d) => sched_sleep(th, d),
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
    let cur = current();
    let o = iv(s, "__owner");
    if o.truthy() {
        if o == cur {
            return Err(th.raise(vm().c.thread_error, "deadlock; recursive locking"));
        }
        sched_wait(th, &mut || !iv(s, "__owner").truthy(), None)?;
    }
    set(s, "__owner", cur);
    Ok(s)
}
fn mutex_unlock(th: &mut Thread, s: Value) -> R {
    if iv(s, "__owner") != current() {
        if iv(s, "__owner").truthy() {
            return Err(th.raise(vm().c.thread_error, "Attempt to unlock a mutex which is locked by another thread/fiber"));
        }
        return Err(th.raise(vm().c.thread_error, "Attempt to unlock a mutex which is not locked"));
    }
    set(s, "__owner", Value::NIL);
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
        let ok = sched_wait(th, &mut || iv(s, "__closed").truthy() || (ary_ref(q_items(s)).len() as i64) < iv(s, "__max").as_fixnum(), dl)?;
        if !ok {
            return Ok(Value::NIL);
        }
        if iv(s, "__closed").truthy() {
            return Err(th.raise(vm().c.closed_queue_error, "queue closed"));
        }
    }
    ary_push(q_items(s), a[0]);
    Ok(s)
}
fn q_pop(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let items = q_items(s);
    if ary_ref(items).is_empty() {
        if iv(s, "__closed").truthy() {
            return Ok(Value::NIL);
        }
        if a.first().is_some_and(|v| v.truthy()) {
            return Err(th.raise(vm().c.thread_error, "queue empty"));
        }
        let t = kw_get(th, kw, "timeout")?;
        let dl = deadline_of(th, t)?;
        let ok = sched_wait(th, &mut || !ary_ref(q_items(s)).is_empty() || iv(s, "__closed").truthy(), dl)?;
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
    let r = sched_wait(th, &mut || ary_ref(token)[0].truthy(), dl);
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
    call_proc(th, data, &args, Value::NIL)
}
fn f_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (_a, _kw) = kwargs(th, a);
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    let f = coro_new(c, fiber_body, b);
    Ok(f)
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
            return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
        }
        let start = match a.first() { Some(&v) if !v.is_nil() => expect_int(th, v)?.max(0) as usize, _ => 1 };
        let n = match a.get(1) { Some(&v) if !v.is_nil() => expect_int(th, v)?.max(0) as usize, _ => usize::MAX };
        for l in backtrace(th, 1 + start).into_iter().take(n) {
            yield1(th, b, crate::kernel::location_new(&l))?;
        }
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
    def_s(tc, "handle_interrupt", -1, |th, _, _, b| call_proc(th, b, &[], Value::NIL));
    def_s(tc, "pending_interrupt?", -1, |_, _, _, _| Ok(Value::FALSE));
    def(tc, "join", -1, t_join);
    def(tc, "value", 0, t_value);
    def(tc, "alive?", 0, |_, s, _, _| { let st = t_status_v(s); Ok(bool_v(st.truthy())) });
    def(tc, "stop?", 0, |_, s, _, _| { let st = t_status_v(s); Ok(bool_v(!st.truthy() || (is_string(st) && str_lossy(st) == "sleep"))) });
    def(tc, "status", 0, |_, s, _, _| Ok(t_status_v(s)));
    def(tc, "[]", 1, |th, s, a, _| { let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; Ok(hash_get(th, iv(s, "__locals"), k)?.unwrap_or(Value::NIL)) });
    def(tc, "[]=", 2, |th, s, a, _| { let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; hash_set(th, iv(s, "__locals"), k, a[1])?; Ok(a[1]) });
    def(tc, "fetch", -1, |th, s, a, b| { if a.is_empty() || a.len() > 2 { return Err(raise_argc(th, a.len(), 1, 2isize)); } let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; match hash_get(th, iv(s, "__locals"), k)? { Some(v) => Ok(v), None if b.truthy() => yield1(th, b, k), None if a.len() > 1 => Ok(a[1]), None => { let e = exc_new(vm().c.key_error, &format!("key not found: {}", inspect_str(th, k)?)); Err(raise_value(th, e)) } } });
    def(tc, "key?", 1, |th, s, a, _| { let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; Ok(bool_v(hash_get(th, iv(s, "__locals"), k)?.is_some())) });
    def(tc, "keys", 0, |th, s, _, _| call_str(th, iv(s, "__locals"), "keys", &[]));
    def(tc, "thread_variable_get", 1, |th, s, a, _| { let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(Value::NIL); } let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; Ok(hash_get(th, h, k)?.unwrap_or(Value::NIL)) });
    def(tc, "thread_variable_set", 2, |th, s, a, _| { let mut h = iv(s, "__tvars"); if !is_hash(h) { h = hash_new(); set(s, "__tvars", h); } let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; hash_set(th, h, k, a[1])?; Ok(a[1]) });
    def(tc, "thread_variable?", 1, |th, s, a, _| { let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(Value::FALSE); } let k = if is_string(a[0]) { intern(&str_lossy(a[0])) } else { a[0] }; Ok(bool_v(hash_get(th, h, k)?.is_some())) });
    def(tc, "thread_variables", 0, |th, s, _, _| { let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(ary_new(vec![])); } call_str(th, h, "keys", &[]) });
    def(tc, "name", 0, |_, s, _, _| Ok(iv(s, "__name")));
    def(tc, "name=", 1, |_, s, a, _| { set(s, "__name", a[0]); Ok(a[0]) });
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
    def(tc, "priority", 0, |_, _, _, _| Ok(Value::fixnum(0)));
    def(tc, "priority=", 1, |_, _, a, _| Ok(a[0]));
    // ThreadGroup: membership is an ivar of the thread; Default holds the rest
    let tg = define_class("ThreadGroup", vm().c.object);
    let tg_default = new_object(tg);
    const_set(tg, intern("Default"), tg_default);
    def(tc, "group", 0, |_, s, _, _| { let g = iv(s, "__group"); Ok(if g.is_nil() { const_get_own(const_get_own(vm().c.object, intern("ThreadGroup")).unwrap(), intern("Default")).unwrap_or(Value::NIL) } else { g }) });
    def(tg, "add", 1, |_, s, a, _| { set(a[0], "__group", s); Ok(s) });
    def(tg, "enclosed?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__enclosed").truthy())));
    def(tg, "enclose", 0, |_, s, _, _| { set(s, "__enclosed", Value::TRUE); Ok(s) });
    def(tg, "list", 0, |th, s, _, _| { let all = call(th, vm().c.thread, intern("list"), &[])?; let out = ary_new(vec![]); for t in ary_ref(all).to_vec() { let g = call(th, t, intern("group"), &[])?; if g == s { ary_push(out, t); } } Ok(out) });
    def(tc, "backtrace", -1, |th, s, _, _| {
        let lines = if s == current() {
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
        Ok(ary_new(lines.iter().map(|l| str_from(l)).collect()))
    });
    def(tc, "native_thread_id", 0, |_, s, _, _| Ok(fix(if s == main_thread_obj() { std::process::id() as i64 } else { 0 })));
    def(tc, "inspect", 0, |_, s, _, _| Ok(str_from(t_inspect_str(s))));
    def(tc, "to_s", 0, |_, s, _, _| Ok(str_from(t_inspect_str(s))));
    // Mutex
    let mc = define_class_under(tc, "Mutex", c.object);
    const_set(c.object, intern("Mutex"), mc);
    def(mc, "lock", 0, |th, s, _, _| mutex_lock(th, s));
    def(mc, "unlock", 0, |th, s, _, _| mutex_unlock(th, s));
    def(mc, "try_lock", 0, |_, s, _, _| { if iv(s, "__owner").truthy() { return Ok(Value::FALSE); } set(s, "__owner", current()); Ok(Value::TRUE) });
    def(mc, "locked?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__owner").truthy())));
    def(mc, "owned?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__owner") == current())));
    def(mc, "synchronize", 0, |th, s, _, b| {
        if b.is_nil() {
            return Err(th.raise(vm().c.thread_error, "must be called with a block"));
        }
        mutex_lock(th, s)?;
        let r = call_proc(th, b, &[], Value::NIL);
        if iv(s, "__owner") == current() {
            set(s, "__owner", Value::NIL);
        }
        r
    });
    def(mc, "sleep", -1, |th, s, a, _| {
        let t0 = Instant::now();
        mutex_unlock(th, s)?;
        let d = match a.first() { Some(&v) if !v.is_nil() => Some(Duration::from_secs_f64(expect_f64(th, v)?.max(0.0))), _ => None };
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
    def_private(qc, "initialize", -1, |th, s, a, _| { if let Some(&v) = a.first() { let v = crate::enumerable::to_vec(th, v)?; set(s, "__q", ary_new(v)); } Ok(Value::NIL) });
    for (n, ar, f) in [
        ("push", -1, q_push as RFn),
        ("<<", 1, q_push),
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
        ("num_waiting", 0, |_, _, _, _| Ok(Value::fixnum(0))),
        ("freeze", 0, |th, s, _, _| { let n = class_name(obj_class(s)); Err(th.type_error(format!("cannot freeze #<{}:0x{:016x}>", n, s.0))) }),
    ] {
        def(qc, n, ar, f);
    }
    let sq = define_class_under(tc, "SizedQueue", qc);
    const_set(c.object, intern("SizedQueue"), sq);
    def_private(sq, "initialize", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; if n <= 0 { return Err(th.arg_error("queue size must be positive")); } set(s, "__max", fix(n)); Ok(Value::NIL) });
    def(sq, "max", 0, |_, s, _, _| Ok(iv(s, "__max")));
    def(sq, "max=", 1, |_, s, a, _| { set(s, "__max", a[0]); Ok(a[0]) });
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
    def_s(fib, "yield", -1, |th, _, a, _| coro_yield(th, pack(a)));
    def_s(fib, "current", 0, |_, _, _, _| { let c = coro_current(); Ok(if c.is_nil() || is_a(c, vm().c.object) && !is_a(c, const_get_own(vm().c.object, intern("Fiber")).unwrap()) { root_fiber() } else { c }) });
    def_s(fib, "[]", 1, |th, _, a, _| { let h = fiber_storage(); Ok(hash_get(th, h, a[0])?.unwrap_or(Value::NIL)) });
    def_s(fib, "[]=", 2, |th, _, a, _| { let h = fiber_storage(); hash_set(th, h, a[0], a[1])?; Ok(a[1]) });
    def_s(fib, "current_scheduler", 0, |_, _, _, _| Ok(Value::NIL));
    def_s(fib, "scheduler", 0, |_, _, _, _| Ok(Value::NIL));
    def_s(fib, "blocking?", 0, |_, _, _, _| Ok(fix(1)));
    def(fib, "resume", -1, |th, s, a, _| {
        if s == root_fiber() {
            return Err(th.raise(const_get_own(vm().c.object, intern("FiberError")).unwrap(), "attempt to resume the current fiber"));
        }
        let arg = if coro_state(s) == Some(CoroState::Created) { ary_new(a.to_vec()) } else { pack(a) };
        coro_resume(th, s, arg)
    });
    def(fib, "alive?", 0, |_, s, _, _| Ok(bool_v(s == root_fiber() || coro_alive(s))));
    def(fib, "blocking?", 0, |_, _, _, _| Ok(Value::FALSE));
    def(fib, "storage", 0, |_, _, _, _| Ok(fiber_storage()));
    def(fib, "inspect", 0, |_, s, _, _| { let st = if s == root_fiber() { "resumed" } else { match coro_state(s) { Some(CoroState::Created) => "created", Some(CoroState::Running) => "resumed", Some(CoroState::Suspended) => "suspended", _ => "terminated" } }; Ok(str_from(format!("#<Fiber:0x{:016x} ({})>", s.0, st))) });
    vm().builtin_features.insert("fiber".into(), |_| Ok(()));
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
