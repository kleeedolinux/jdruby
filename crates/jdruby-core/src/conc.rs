//! Thread, Mutex, Queue, SizedQueue, ConditionVariable, Monitor, Fiber.
//!
//! Threads are the runtime's cooperative green threads (jdruby-runtime sched.rs):
//! each Thread object owns a scheduler context (`__ctx`, a coroutine) whose
//! locals slot points back at the Thread. A thread runs until it blocks
//! (join/value, Mutex#lock, Queue#pop, ConditionVariable#wait, sleep, Thread.pass)
//! or reaches a time-slice poll. Fibers are plain coroutines (fiber.rs).
use crate::util::*;
use jdruby_runtime::*;
use std::time::{Duration, Instant};

#[path = "conc/ractor.rs"]
mod ractor;
pub(crate) use ractor::{ractor_set_stdio, ractor_stdio};
pub(crate) use ractor::{ractor_after_fork, ractor_before_fork};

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
fn thread_main() -> Value {
    let main = iv(current(), "__ractor_main");
    if main.is_nil() { main_thread_obj() } else { main }
}

// These wrappers use hidden ivars for state that CRuby stores in native
// structs. A dup or clone only copies the ordinary Ruby instance variables.
static SYNC_CLASSES: std::sync::OnceLock<[Value; 4]> = std::sync::OnceLock::new();
pub(crate) fn sync_class(cls: Value) -> bool {
    SYNC_CLASSES.get().is_some_and(|bases| ancestors(cls).iter().any(|c| bases.contains(c)))
}
/// Ractor and Port have mutable runtime state which is deliberately shared.
fn ractor_reference(v: Value) -> bool {
    !v.is_heap() || is_moved(v) || is_class_or_module(v) || ractor::handle(v)
}
/// Typed objects whose state cannot be shared just by freezing the wrapper.
fn private_state(v: Value) -> bool {
    if is_kind(v, Kind::Object) {
        return is_a(v, vm().c.thread) || sync_class(obj_class(v));
    }
    [Kind::Binding, Kind::Fiber, Kind::Thread, Kind::Io, Kind::Enumerator, Kind::Data].iter().any(|&k| is_kind(v, k))
}
/// Inspect the full graph without calling user methods, even on BasicObject
/// or a hostile #frozen? override. visit_references includes Hash defaults,
/// Struct fields, Range endpoints, and ivars. A cycle succeeds only after
/// every other edge has been checked too.
pub(crate) fn ractor_shareable(obj: Value) -> bool {
    if ractor_reference(obj) {
        return true;
    }
    if !is_frozen(obj) {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![obj];
    while let Some(v) = stack.pop() {
        if !seen.insert(v) || ractor_reference(v) {
            continue;
        }
        if !is_frozen(v) || private_state(v) {
            return false;
        }
        if is_proc(v) || is_kind(v, Kind::Method) {
            if !iv(v, "__ractor_shareable").truthy() {
                return false;
            }
            continue;
        }
        crate::objspace::visit_references(v, |child| stack.push(child));
    }
    true
}
fn ractor_error_class(name: &str) -> Value {
    const_get_own(vm().c.object, intern("Ractor"))
        .filter(|&r| is_class(r))
        .and_then(|r| const_get_own(r, intern(name)))
        .filter(|&c| is_class(c) && class_includes(c, vm().c.exception))
        .unwrap_or(vm().c.runtime_error)
}

/// Keep the runtime's own class for invalidated senders. A Ruby caller
/// cannot supply a replacement class or redirect the move by rebinding
/// the Ractor::MovedObject constant.
fn moved_class() -> Value {
    static MOVED: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    *MOVED.get_or_init(|| {
        let c = class_new(vm().c.basic_object);
        cdata(c).alloc = None;
        vm().roots.push(c);
        c
    })
}

/// A per-message identity table also breaks cycles. Each entry and its
/// copy stay rooted across user callbacks until the operation completes.
struct MessageCopy {
    moving: bool,
    copies: std::collections::HashMap<Value, Value>,
    pending: Vec<Value>,
}
impl MessageCopy {
    fn copy_ref(&mut self, th: &mut Thread, value: Value) -> R {
        if !value.is_heap() || is_kind(value, Kind::Internal) || is_kind(value, Kind::Env) || is_kind(value, Kind::IClass) {
            return Ok(value);
        }
        if let Some(&copy) = self.copies.get(&value) {
            return Ok(copy);
        }
        if ractor_shareable(value) {
            return Ok(value);
        }
        if is_proc(value) || is_kind(value, Kind::Method) || is_kind(value, Kind::Binding) || is_a(value, vm().c.thread) {
            return Err(th.type_error(format!("allocator undefined for {}", class_name(obj_class(value)))));
        }
        // Native payloads cannot be relocated by copying the Ruby wrapper.
        // Copies of synchronization objects get a fresh wrapper or
        // reject initialize_copy.
        let opaque = is_kind(value, Kind::Data) || is_kind(value, Kind::Enumerator)
            || is_kind(value, Kind::Struct) && typed::<crate::struct_::StructData>(value).is_none();
        if opaque || self.moving && (private_state(value) || hdr(value).flags & FL_FINALIZE != 0) {
            let op = if self.moving { "move" } else { "copy" };
            return Err(th.raise(ractor_error_class("Error"), format!("can not {} {} object.", op, class_name(obj_class(value)))));
        }
        root(value);
        let copy = root(if self.moving {
            crate::kernel::obj_for_move(th, value)?
        } else {
            crate::kernel::k_clone(th, value, &[], Value::NIL)?
        });
        if copy == value {
            return Err(th.raise(ractor_error_class("Error"), "can not copy the object"));
        }
        self.copies.insert(value, copy);
        // initialize_clone can add a self-reference to the new object.
        // It is already a destination and must not be cloned recursively.
        self.copies.insert(copy, copy);
        self.pending.push(copy);
        Ok(copy)
    }

    fn fields(&mut self, th: &mut Thread, obj: Value) -> R<()> {
        let mut i = 0;
        while let Some(&mut val) = ivar_slot(obj, i) {
            let replacement = self.copy_ref(th, val)?;
            if replacement != val {
                ivar_set_idx(obj, i, replacement);
            }
            i += 1;
        }
        if is_array(obj) {
            let entries = ary_ref(obj).to_vec();
            root_all(&entries);
            for (i, old) in entries.into_iter().enumerate() {
                let val = self.copy_ref(th, old)?;
                if val != old && i < ary_ref(obj).len() {
                    ary_set(obj, i, val);
                }
            }
        } else if is_hash(obj) {
            // A child #initialize_clone may run Ruby code. Snapshot the
            // table before following any edge and rewire it only once.
            let table = if self.moving {
                obj
            } else {
                let table = root(hash_with_capacity(hash_len(obj)));
                hash_copy_into(table, obj);
                table
            };
            let default = root(rhash(obj).h.default);
            let proc = root(rhash(obj).h.default_proc);
            for (key, value) in hash_pairs(table) {
                self.copy_ref(th, key)?;
                self.copy_ref(th, value)?;
            }
            let default = self.copy_ref(th, default)?;
            let proc = self.copy_ref(th, proc)?;
            hash_relocate_entries(table, &self.copies);
            if table != obj {
                hash_copy_into(obj, table);
            }
            hash_set_default(obj, default);
            hash_set_default_proc(obj, proc);
        } else if is_range(obj) {
            let beg = self.copy_ref(th, rrange(obj).beg)?;
            let end = self.copy_ref(th, rrange(obj).end)?;
            rrange(obj).beg = beg;
            rrange(obj).end = end;
            wb(obj, beg);
            wb(obj, end);
        } else if let Some(data) = typed::<crate::struct_::StructData>(obj) {
            let fields = data.vals().to_vec();
            root_all(&fields);
            for (i, old) in fields.into_iter().enumerate() {
                let val = self.copy_ref(th, old)?;
                if let Some(data) = typed::<crate::struct_::StructData>(obj) {
                    data.set(i, val);
                    wb(obj, val);
                }
            }
        } else if let Some(m) = typed::<crate::regexp::Md>(obj) {
            let (string, re) = (m.str, m.re);
            let string = self.copy_ref(th, string)?;
            let re = self.copy_ref(th, re)?;
            let m = typed::<crate::regexp::Md>(obj).unwrap();
            m.str = string;
            m.re = re;
            wb(obj, string);
            wb(obj, re);
        } else if let Some(c) = typed::<crate::complex::Cpx>(obj) {
            let (re, im) = (c.re, c.im);
            let re = self.copy_ref(th, re)?;
            let im = self.copy_ref(th, im)?;
            let c = typed::<crate::complex::Cpx>(obj).unwrap();
            c.re = re;
            c.im = im;
            wb(obj, re);
            wb(obj, im);
        }
        Ok(())
    }
}
fn ractor_copy(th: &mut Thread, obj: Value, moving: bool) -> R {
    let _g = root_scope();
    let mut graph = MessageCopy { moving, copies: Default::default(), pending: Vec::new() };
    let result = graph.copy_ref(th, obj)?;
    while let Some(copy) = graph.pending.pop() {
        graph.fields(th, copy)?;
    }
    if moving && !graph.copies.is_empty() {
        // Commit only after every field succeeded. No Ruby dispatch while
        // the source graph is being invalidated.
        let cls = moved_class();
        for (&source, &dest) in &graph.copies {
            if source == dest {
                continue;
            }
            hdr(source).class = cls;
            wb(source, cls);
            jdruby_gc::fl_clear(source, FL_SINGLETON);
            jdruby_gc::fl_set(source, FL_MOVED | FL_FROZEN);
        }
        vm().hier_serial += 1;
        vm().method_serial += 1;
    }
    Ok(result)
}

/// Preserve the exact shape of the lexical environment expected by compiled
/// code. Only the referenced, shareable locals are copied into its slots.
/// The creator's frames and block must not be retained by the isolated copy.
fn isolate_proc(th: &mut Thread, proc: Value, receiver: Value, actor: bool) -> R {
    let isolation = ractor_error_class("IsolationError");
    if !ractor_shareable(receiver) {
        let msg = format!("Proc's self is not shareable: {}", inspect_str(th, proc)?);
        return Err(th.raise(isolation, msg));
    }
    if rproc(proc).native.is_some() {
        if !is_symbol(rproc(proc).extra) {
            return Err(th.raise(vm().c.runtime_error, "not supported yet"));
        }
    } else {
        let _g = root_scope();
        let p = rproc(proc);
        let captures = proc_outer_variables(p.meta);
        let uses_yield = captures.iter().any(|(name, _, _)| name == "yield");
        let forbidden: Vec<_> = captures.iter()
            .filter(|(name, write, _)| name != "yield" && (actor || *write))
            .map(|(name, _, _)| name.as_str())
            .collect();
        let action = if actor { "isolate a Proc" } else { "make a Proc shareable" };
        if !forbidden.is_empty() {
            let suffix = if uses_yield { " and uses 'yield'." } else { "." };
            return Err(th.arg_error(format!("can not {action} because it accesses outer variables ({}){suffix}", forbidden.join(", "))));
        }
        if uses_yield {
            return Err(th.arg_error(format!("can not {action} because it uses 'yield'.")));
        }
        let meta = if p.meta.is_null() { p.meta } else { unsafe { (*p.meta).parent } };
        let src = root(binding_new(p.self_, p.env, meta, p.cref));
        let (_, cref, scopes) = binding_info(src).unwrap();
        let mut env = Value::NIL;
        for slots in scopes {
            env = root(unsafe { jd_rt_env_new(std::ptr::null_mut(), env, slots.len() as u64) });
        }
        let dst = root(binding_new(receiver, env, meta, cref));
        for (name, _, assignments) in captures {
            let key = intern(&name);
            let Some((v, count)) = binding_capture(src, key, assignments) else {
                return Err(th.raise(isolation, format!("cannot isolate outer variable '{}'", name)));
            };
            if count >= 2 {
                return Err(th.raise(isolation, format!("cannot make a shareable Proc because the outer variable '{name}' may be reassigned.")));
            }
            if !ractor_shareable(v) {
                let desc = inspect_str(th, v)?;
                return Err(th.raise(isolation, format!("cannot make a shareable Proc because it can refer unshareable object {} from variable '{}'", desc, name)));
            }
            binding_local_set(dst, key, v);
        }
        isolate_env_chain(env);
        let p = rproc(proc);
        p.self_ = receiver;
        p.env = env;
        p.creator = std::ptr::null_mut();
        p.home = std::ptr::null_mut();
        p.home_lambda = Value::NIL;
        p.outer_blk = Value::NIL;
        p.isolated_yield = true;
        p.creator_data = Value::NIL;
        p.creator_env = Value::NIL;
        wb(proc, receiver);
        wb(proc, env);
    }
    set(proc, "__ractor_shareable", Value::TRUE);
    Ok(freeze(proc))
}
fn make_shareable(th: &mut Thread, obj: Value) -> R {
    let _g = root_scope();
    let mut stack = vec![root(obj)];
    let mut seen = std::collections::HashSet::new();
    while let Some(v) = stack.pop() {
        if !seen.insert(v) || ractor_reference(v) {
            continue;
        }
        if is_proc(v) {
            if !iv(v, "__ractor_shareable").truthy() {
                isolate_proc(th, v, rproc(v).self_, false)?;
            }
            continue;
        }
        if private_state(v) {
            let desc = inspect_str(th, v)?;
            return Err(th.raise(ractor_error_class("Error"), format!("can not make shareable object for {}", desc)));
        }
        if is_kind(v, Kind::Method) {
            let mut ok = true;
            crate::objspace::visit_references(v, |child| ok &= ractor_shareable(child));
            if !ok {
                let desc = inspect_str(th, v)?;
                return Err(th.raise(ractor_error_class("Error"), format!("can not make shareable object for {} because it refers unshareable objects", desc)));
            }
            set(v, "__ractor_shareable", Value::TRUE);
        }
        if !is_frozen(v) {
            call_str(th, v, "freeze", &[])?;
            if !is_frozen(v) {
                return Err(th.raise(ractor_error_class("Error"), "#freeze does not freeze object correctly"));
            }
        }
        // A custom #freeze may install additional ivars.
        crate::objspace::visit_references(v, |child| stack.push(root(child)));
    }
    Ok(obj)
}
fn thread_obj(cls: Value) -> Value {
    let t = new_object(cls);
    set(t, "__locals", hash_new());
    set(t, "__name", Value::NIL);
    let report = iv(vm().c.thread, "__report_all");
    set(t, "__report", bool_v(report.is_nil() || report.truthy()));
    t
}
fn ctx_of(t: Value) -> Value {
    iv(t, "__ctx")
}
fn deadline_of(th: &mut Thread, v: Option<Value>) -> R<Option<Instant>> {
    match v {
        Some(v) if !v.is_nil() => {
            let f = expect_f64(th, v)?;
            let now = Instant::now();
            let d = Duration::try_from_secs_f64(f.max(0.0)).unwrap_or(Duration::MAX);
            Ok(now.checked_add(d))
        }
        _ => Ok(None),
    }
}
fn unlock_all(th: &mut Thread, t: Value) {
    let h = iv(t, "__held");
    if is_array(h) && !ary_ref(h).is_empty() {
        let _g = root_scope();
        let p = root(th.clear_pending());
        let held = ary_ref(h).to_vec();
        root_all(&held);
        for m in held {
            if iv(m, "__owner") == t {
                set(m, "__owner", Value::NIL);
                set(m, "__ofib", Value::NIL);
                let _ = unblock_waiters(th, m, "__fwait", 1);
            }
        }
        ary(h).clear();
        th.head.pending = p;
    }
}
/// Like rb_thread_terminate_all, release main's locks, interrupt every
/// worker, then drive their active stacks through ensure. Separate fibers
/// left suspended by Fiber.yield must not be resumed during teardown.
fn terminate_threads(th: &mut Thread) {
    let _g = root_scope();
    let pending = root(th.clear_pending());
    let me = current();
    // Make every blocked context eligible to run even when teardown was
    // reached through a thread holding a lock.
    unlock_all(th, me);
    loop {
        let all = iv(vm().c.thread, "__all");
        if !is_array(all) {
            break;
        }
        let _round = root_scope();
        let live: Vec<_> = ary_ref(all).iter().copied().filter(|&t| t != me && sched_alive(ctx_of(t))).collect();
        if live.is_empty() {
            break;
        }
        root_all(&live);
        for &t in &live {
            set(t, "__killed", Value::TRUE);
            sched_interrupt(ctx_of(t), kill_token());
        }
        if sched_wait(th, &mut || live.iter().all(|&t| !sched_alive(ctx_of(t))), None).is_err() {
            // A deadlock in cleanup cannot replace the original exit status.
            th.clear_pending();
            break;
        }
    }
    th.head.pending = pending;
}
/// Body of every green thread: data = [thread, block, args, keywords].
fn thread_body(th: &mut Thread, data: Value, _arg: Value) -> R {
    let result = run_thread(th, data);
    let _g = root_scope();
    if let Ok(value) = &result {
        root(*value);
    }
    // Thread.list is a live registry. A finished thread and its result
    // stay reachable through user-held Thread objects and joiners.
    let all = iv(vm().c.thread, "__all");
    if is_array(all) {
        let me = current();
        ary(all).retain(|&v| v != me);
    }
    result
}
fn run_thread(th: &mut Thread, data: Value) -> R {
    let d = ary_ref(data).to_vec();
    let (t, b, args) = (d[0], d[1], ary_ref(d[2]).to_vec());
    let mut r = trace_fire(th, trace_ev::THREAD_BEGIN, std::ptr::null_mut(), Value::NIL)
        .and_then(|_| sched_check_interrupt(th, false))
        .and_then(|_| call_proc_kw(th, b, &args, Value::NIL, d[3].truthy()));
    // thread_start_func_2 closes the scheduler and fires :thread_end on
    // every exit path, including a kill or an exception from user code.
    let _g = root_scope();
    if let Ok(value) = &r {
        root(*value);
    }
    if !iv(t, "__scheduler").is_nil() {
        let pending = root(th.clear_pending());
        match scheduler_close(th, t) {
            Ok(()) => th.head.pending = pending,
            Err(e) => r = Err(e),
        }
    }
    if let Err(e) = trace_fire(th, trace_ev::THREAD_END, std::ptr::null_mut(), Value::NIL) {
        r = Err(e);
    }
    // fibers joining this thread through their scheduler get scheduler.unblock
    let w = iv(t, "__fjoin");
    if is_array(w) && !ary_ref(w).is_empty() {
        let _g = root_scope();
        let p = root(th.clear_pending());
        let waiters = ary_ref(w).to_vec();
        root_all(&waiters);
        for e in waiters.into_iter().rev() {
            let (f, sch, jt) = (ary_ref(e)[0], ary_ref(e)[1], ary_ref(e)[2]);
            let _ = call_str(th, sch, "unblock", &[jt, f]);
            th.clear_pending();
        }
        th.head.pending = p;
    }
    unlock_all(th, t);
    if t == iv(t, "__ractor_main") {
        return ractor::complete(th, t, r);
    }
    if r.is_err() && is_kill_token(th.pending()) {
        // Thread#kill: ensure blocks have run; the thread ends normally with nil
        th.clear_pending();
        return Ok(Value::NIL);
    }
    if r.is_err() && is_a(th.pending(), vm().c.system_exit) {
        // A SystemExit also interrupts the main thread of this Ractor.
        // Keep it on the worker for a subsequent #join or #value.
        sched_interrupt(ctx_of(thread_main()), th.pending());
        return r;
    }
    if r.is_err() {
        let p = th.pending();
        if is_exception(p) && !is_a(p, vm().c.system_exit) {
            if iv(t, "__report").truthy() {
                let msg = format!("{} terminated with exception (report_on_exception is true):\n{}", t_inspect_str(t), format_exception(th, p));
                th.head.pending = Value::NIL;
                let _ = crate::io::write_err(th, msg.as_bytes());
                th.head.pending = p;
            }
            // abort_on_exception (the thread's or Thread.abort_on_exception): the
            // exception is raised in the main thread too (CRuby rb_threadptr_raise main)
            let abort = iv(t, "__abort").truthy() || ivar_get(vm().c.thread, intern("__abort_all")).truthy();
            if abort {
                sched_interrupt(ctx_of(thread_main()), p);
            }
        }
    }
    r
}
fn t_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let _g = root_scope();
    let t = root(thread_obj(c));
    let kw = th.take_kw();
    call_kw(th, t, sym::INITIALIZE, a, b, kw)?;
    if ctx_of(t).is_nil() {
        return Err(th.raise(vm().c.thread_error, format!("uninitialized thread - check '{}#initialize'", class_name(c))));
    }
    Ok(t)
}
/// Thread.start and Thread.fork bypass subclass overrides of #initialize.
fn t_start(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    let _g = root_scope();
    t_initialize(th, root(thread_obj(c)), a, b)
}
fn t_initialize(th: &mut Thread, t: Value, a: &[Value], b: Value) -> R {
    start_thread(th, t, a, b, None)
}
fn start_thread(th: &mut Thread, t: Value, a: &[Value], b: Value, ractor: Option<Value>) -> R {
    if b.is_nil() {
        return Err(th.raise(vm().c.thread_error, "must be called with a block"));
    }
    if !ctx_of(t).is_nil() || t == main_thread_obj() {
        let loc = iv(t, "__loc");
        let suffix = if is_string(loc) { format!(" - {}", str_lossy(loc)) } else { String::new() };
        return Err(th.raise(vm().c.thread_error, format!("already initialized thread{}", suffix)));
    }
    let kw = th.take_kw();
    let parent = current();
    let group = iv(parent, "__group");
    if is_frozen(group) {
        return Err(th.raise(vm().c.thread_error, "can't start a new thread (frozen ThreadGroup)"));
    }
    if let Some(r) = ractor {
        // Ownership belongs to the execution context, so replacing fiber
        // storage or user-defined thread variables cannot change it.
        set(t, "__ractor", r);
        set(t, "__ractor_main", t);
    } else {
        if iv(parent, "__ractor").truthy() {
            set(t, "__ractor", iv(parent, "__ractor"));
            set(t, "__ractor_main", iv(parent, "__ractor_main"));
        }
    }
    set(t, "__group", group);
    set(t, "__prio", iv(parent, "__prio"));
    let _g = root_scope();
    // the block's file:line for #inspect / #to_s (rb_thread_to_s)
    let loc = call_str(th, b, "source_location", &[])?;
    if is_array(loc) && ary_ref(loc).len() >= 2 && is_string(ary_ref(loc)[0]) {
        let s = format!("{}:{}", str_lossy(ary_ref(loc)[0]), inspect_str(th, ary_ref(loc)[1])?);
        set(t, "__loc", str_from(s));
    }
    let data = root(ary_new(vec![t, b, ary_new(a.to_vec()), bool_v(kw)]));
    // a new Thread starts with a copy of the creating fiber's storage (CRuby
    // thread_create_core: storage = rb_fiber_storage_get dup; compat7)
    let cur = fiber_storage();
    if is_hash(cur) {
        let d = crate::kernel::obj_dup(th, cur)?;
        set(t, "__fstore", d);
    }
    let ctx = sched_try_spawn(vm().c.object, thread_body, data)
        .ok_or_else(|| th.raise(vm().c.thread_error, "can't alloc thread"))?;
    if let Some(handle) = ractor {
        coro_payload(ctx).unwrap().ractor_id = ractor::id(handle);
    }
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
/// Thread.list lists only living threads of the current Ractor.
fn t_list(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let tc = vm().c.thread;
    let all = ivar_get(tc, intern("__all"));
    let scope = iv(current(), "__ractor");
    let mut live = if scope.is_nil() { vec![main_thread_obj()] } else { vec![] };
    if is_array(all) {
        let alive: Vec<Value> = ary_ref(all).iter().copied().filter(|&t| sched_alive(ctx_of(t))).collect();
        live.extend(alive.iter().copied().filter(|&t| iv(t, "__ractor") == scope));
        ary_replace(all, alive);
    }
    Ok(ary_new(live))
}
/// Give the other threads a turn during a busy loop polling another thread's status.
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
    let n = if is_string(name) { format!("@{}", str_lossy(name)) } else { String::new() };
    let loc = iv(t, "__loc");
    let l = if is_string(loc) { format!("{} ", str_lossy(loc)) } else { String::new() };
    format!("#<{}:0x{:016x}{} {}{}>", class_name(obj_class(t)), t.0, n, l, s)
}
/// These internal exits run ensure blocks but cannot be intercepted by
/// Kernel#catch, even if the caller guesses a private symbol.
const THROW_THREAD_KILL: u64 = THROW_CATCH + 1;
const THROW_FIBER_KILL: u64 = THROW_CATCH + 2;
fn kill_token() -> Value {
    throw_new(THROW_THREAD_KILL, std::ptr::null_mut(), Value::NIL, Value::NIL, Value::NIL)
}
fn is_kill_token(p: Value) -> bool {
    is_internal(p, INT_THROW) && rthrow(p).kind == THROW_THREAD_KILL
}
/// Thread#kill/exit/terminate: the target's current or next blocking call
/// unwinds (sched_interrupt); the current thread unwinds at once. Killing the
/// main thread exits the process (SystemExit), like CRuby.
fn t_kill(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if !is_a(s, vm().c.thread) {
        return Err(th.type_error(format!("wrong argument type {} (expected Thread)", class_name(obj_class(s)))));
    }
    if iv(s, "__killed").truthy() || (s != main_thread_obj() && !sched_alive(ctx_of(s))) {
        return Ok(s);
    }
    let is_main = s == main_thread_obj();
    if !is_main {
        set(s, "__killed", Value::TRUE);
    }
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
    let ctx = ctx_of(s);
    if s != main_thread_obj() && !sched_alive(ctx) {
        return Ok(Value::NIL);
    }
    let e = raise_args_exc(th, a)?;
    sched_interrupt(ctx, e);
    if s == current() {
        sched_check_interrupt(th, false)?;
    }
    Ok(Value::NIL)
}
fn t_pending(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let ctx = ctx_of(s);
    if (ctx.is_nil() && s != main_thread_obj()) || !sched_pending_interrupt(ctx, None) {
        return Ok(Value::FALSE);
    }
    check_args(th, a, 0, 1)?;
    if let Some(&cls) = a.first() {
        if !is_class_or_module(cls) {
            return Err(th.type_error("class or module required for rescue clause"));
        }
        return Ok(bool_v(sched_pending_interrupt(ctx, Some(cls))));
    }
    Ok(Value::TRUE)
}
fn t_join(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let dl = deadline_of(th, a.first().copied())?;
    Ok(if join_result(th, s, dl)?.is_some() { s } else { Value::NIL })
}
fn t_value(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(join_result(th, s, None)?.unwrap_or(Value::NIL))
}
fn join_result(th: &mut Thread, s: Value, dl: Option<Instant>) -> R<Option<Value>> {
    if s == current() {
        return Err(th.raise(vm().c.thread_error, "Target thread must not be current thread"));
    }
    if s == thread_main() {
        return Err(th.raise(vm().c.thread_error, "Target thread must not be main thread"));
    }
    let ctx = ctx_of(s);
    if ctx.is_nil() {
        return Ok(Some(Value::NIL));
    }
    let sch = current_scheduler();
    if !sch.is_nil() && sched_alive(ctx) {
        // scheduler.block(thread, timeout); the finishing thread calls
        // scheduler.unblock(joiner's thread, fiber) (thread_body)
        let _g = root_scope();
        let entry = root(ary_new(vec![fiber_current(), sch, current()]));
        add_waiter(s, "__fjoin", entry);
        let mut r = Ok(());
        while sched_alive(ctx) && !dl.is_some_and(|d| Instant::now() >= d) {
            let tv = dl.map_or(Value::NIL, |d| float_new(d.saturating_duration_since(Instant::now()).as_secs_f64()));
            if let Err(e) = call_str(th, sch, "block", &[s, tv]) {
                r = Err(e);
                break;
            }
        }
        remove_waiter(s, "__fjoin", entry);
        r?;
        if sched_alive(ctx) {
            return Ok(None);
        }
    }
    sched_join(th, ctx, dl)
}
fn t_wakeup(th: &mut Thread, t: Value, _a: &[Value], _b: Value) -> R {
    if t != main_thread_obj() && !sched_alive(ctx_of(t)) {
        return Err(th.raise(vm().c.thread_error, "killed thread"));
    }
    set(t, "__wakeup", Value::TRUE);
    Ok(t)
}
/// A parked green thread isn't associated with a native thread. Only the
/// running context can report the OS id of the VM thread.
fn t_native_id(_th: &mut Thread, t: Value, _a: &[Value], _b: Value) -> R {
    if t != current() {
        return Ok(Value::NIL);
    }
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn gettid() -> i32;
        }
        Ok(fix(unsafe { gettid() } as i64))
    }
    #[cfg(not(target_os = "linux"))]
    Ok(fix(std::process::id() as i64))
}
fn tg_add(th: &mut Thread, group: Value, a: &[Value], _b: Value) -> R {
    let t = a[0];
    if !is_a(t, vm().c.thread) {
        return Err(th.type_error(format!("wrong argument type {} (expected Thread)", class_name(obj_class(t)))));
    }
    for (g, dir) in [(group, "to"), (iv(t, "__group"), "from")] {
        if is_frozen(g) {
            return Err(th.raise(vm().c.thread_error, format!("can't move {} the frozen thread group", dir)));
        }
        if iv(g, "__enclosed").truthy() {
            return Err(th.raise(vm().c.thread_error, format!("can't move {} the enclosed thread group", dir)));
        }
    }
    set(t, "__group", group);
    Ok(group)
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
fn add_waiter(s: Value, key: &str, entry: Value) {
    let mut w = iv(s, key);
    if !is_array(w) {
        w = ary_new(vec![]);
        set(s, key, w);
    }
    ary_push(w, entry);
}
fn remove_waiter(s: Value, key: &str, entry: Value) {
    let w = iv(s, key);
    if let Some(i) = ary_ref(w).iter().position(|&e| e == entry) {
        ary(w).remove(i);
    }
}
/// A scheduler may yield in either callback. Detach a waiter before
/// unblocking it and always unlink on return, including a timeout or raise.
fn block_waiter(th: &mut Thread, s: Value, key: &str, sch: Value, timeout: Value) -> R<()> {
    let _g = root_scope();
    let entry = root(ary_new(vec![fiber_current(), sch]));
    add_waiter(s, key, entry);
    let r = call_str(th, sch, "block", &[s, timeout]);
    remove_waiter(s, key, entry);
    r.map(|_| ())
}
fn unblock_waiters(th: &mut Thread, s: Value, key: &str, count: usize) -> R<()> {
    let w = iv(s, key);
    if is_array(w) {
        for _ in 0..count.min(ary_ref(w).len()) {
            if ary_ref(w).is_empty() {
                break;
            }
            let _g = root_scope();
            let e = root(ary(w).remove(0));
            let (f, sch) = (ary_ref(e)[0], ary_ref(e)[1]);
            call_str(th, sch, "unblock", &[s, f])?;
        }
    }
    Ok(())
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
            while iv(s, "__owner").truthy() {
                block_waiter(th, s, "__fwait", sch, Value::NIL)?;
            }
        } else {
            sched_wait(th, &mut || !iv(s, "__owner").truthy(), None)?;
        }
    }
    mutex_acquire(s, cur);
    Ok(s)
}
fn mutex_acquire(s: Value, cur: Value) {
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
    set(s, "__ofib", Value::NIL);
    let h = iv(current(), "__held");
    if is_array(h) {
        if let Some(p) = ary_ref(h).iter().rposition(|&x| x == s) {
            ary(h).remove(p);
        }
    }
    unblock_waiters(th, s, "__fwait", 1)?;
    Ok(s)
}
fn mutex_sleep(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let timeout = arg(a, 0);
    let t0 = Instant::now();
    let deadline = if timeout.is_nil() {
        None
    } else {
        let secs = expect_f64(th, timeout)?;
        if secs < 0.0 {
            return Err(th.arg_error("time interval must not be negative"));
        }
        let d = Duration::try_from_secs_f64(secs).map_err(|_| th.range_error("time interval out of range"))?;
        t0.checked_add(d)
    };
    let t = current();
    set(t, "__wakeup", Value::FALSE);
    mutex_unlock(th, s)?;
    let sch = current_scheduler();
    let r = if sch.is_nil() {
        sched_wait(th, &mut || iv(t, "__wakeup").truthy(), deadline)
    } else {
        call_str(th, sch, "kernel_sleep", &[timeout]).map(|_| true)
    };
    // rb_mut_sleep reacquires even if the sleep raised, and a kill while
    // waiting for the lock may unwind only after ownership is restored.
    let _g = root_scope();
    let pending = root(th.clear_pending());
    sched_uninterruptible(th, |th| mutex_lock(th, s))?;
    th.head.pending = pending;
    let woken = r?;
    sched_check_interrupt(th, true)?;
    Ok(if woken { fix(t0.elapsed().as_secs_f64().round() as i64) } else { Value::NIL })
}
fn q_items(th: &mut Thread, s: Value) -> R {
    let a = iv(s, "__q");
    if is_array(a) {
        return Ok(a);
    }
    let desc = inspect_str(th, s)?;
    Err(th.type_error(format!("{desc} not initialized")))
}
fn q_max(s: Value) -> i64 {
    let n = iv(s, "__max");
    if n.is_fixnum() { n.as_fixnum() } else { 0 }
}
fn q_wait(th: &mut Thread, s: Value, key: &str, timeout: Option<Value>, mut ready: impl FnMut() -> bool) -> R<bool> {
    let dl = deadline_of(th, timeout)?;
    let sch = current_scheduler();
    if sch.is_nil() {
        q_waiting(s, 1);
        let r = sched_wait(th, &mut ready, dl);
        q_waiting(s, -1);
        return r;
    }
    while !ready() {
        if dl.is_some_and(|d| Instant::now() >= d) {
            return Ok(false);
        }
        q_waiting(s, 1);
        let r = block_waiter(th, s, key, sch, timeout.unwrap_or(Value::NIL));
        q_waiting(s, -1);
        r?;
    }
    Ok(true)
}
fn q_push(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if iv(s, "__closed").truthy() {
        return Err(th.raise(vm().c.closed_queue_error, "queue closed"));
    }
    ary_push(q_items(th, s)?, a[0]);
    unblock_waiters(th, s, "__fwait", 1)?;
    Ok(s)
}
fn sq_push(th: &mut Thread, s: Value, args: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, args);
    check_args(th, &a, 1, 2)?;
    let timeout = queue_timeout(th, kw)?;
    let non_block = a.get(1).is_some_and(|v| v.truthy());
    if non_block && timeout.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("can't set a timeout if non_block is enabled"));
    }
    q_items(th, s)?;
    let full = || (ary_ref(iv(s, "__q")).len() as i64) >= q_max(s);
    if full() {
        if non_block {
            return Err(th.raise(vm().c.thread_error, "queue full"));
        }
        if !q_wait(th, s, "__fpush", timeout, || iv(s, "__closed").truthy() || !full())? {
            return Ok(Value::NIL);
        }
    }
    q_push(th, s, &a, b)
}
fn check_keywords(th: &mut Thread, kw: Option<Value>, allowed: &[&str]) -> R<()> {
    let mut unknown = Vec::new();
    if let Some(h) = kw {
        for (key, _) in hash_pairs(h) {
            if !allowed.iter().any(|name| key == intern(name)) {
                unknown.push(inspect_str(th, key)?);
            }
        }
    }
    if !unknown.is_empty() {
        let plural = if unknown.len() > 1 { "s" } else { "" };
        return Err(th.arg_error(format!("unknown keyword{}: {}", plural, unknown.join(", "))));
    }
    Ok(())
}
fn queue_timeout(th: &mut Thread, kw: Option<Value>) -> R<Option<Value>> {
    check_keywords(th, kw, &["timeout"])?;
    let timeout = kw_get(th, kw, "timeout")?;
    q_timeout_check(th, timeout)?;
    Ok(timeout)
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
    check_args(th, &a, 0, 1)?;
    let timeout = queue_timeout(th, kw)?;
    let non_block = a.first().is_some_and(|v| v.truthy());
    if non_block && timeout.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("can't set a timeout if non_block is enabled"));
    }
    if ary_ref(q_items(th, s)?).is_empty() {
        if non_block {
            return Err(th.raise(vm().c.thread_error, "queue empty"));
        }
        if iv(s, "__closed").truthy() {
            return Ok(Value::NIL);
        }
        let ready = || !ary_ref(iv(s, "__q")).is_empty() || iv(s, "__closed").truthy();
        if !q_wait(th, s, "__fwait", timeout, ready)? || ary_ref(q_items(th, s)?).is_empty() {
            return Ok(Value::NIL);
        }
    }
    let items = q_items(th, s)?;
    let v = ary(items).remove(0);
    let max = iv(s, "__max");
    if max.is_fixnum() && (ary_ref(items).len() as i64) < max.as_fixnum() {
        let _g = root_scope();
        root(v);
        unblock_waiters(th, s, "__fpush", 1)?;
    }
    Ok(v)
}
fn queue_close(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if !iv(s, "__closed").truthy() {
        set(s, "__closed", Value::TRUE);
        unblock_waiters(th, s, "__fwait", usize::MAX)?;
        unblock_waiters(th, s, "__fpush", usize::MAX)?;
    }
    Ok(s)
}
fn undumpable(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Err(th.type_error(format!("can't dump {}", class_name(obj_class(s)))))
}
fn cv_wait(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let m = a[0];
    let timeout = arg(a, 1);
    let _g = root_scope();
    let waiter = root(ary_new(vec![current(), m, fiber_current(), current_scheduler()]));
    add_waiter(s, "__waiters", waiter);
    let r = if const_get_own(vm().c.thread, intern("Mutex")) == Some(class_of(m)) {
        mutex_sleep(th, m, &[timeout], b)
    } else {
        // Custom lock objects only need #sleep(timeout), including nil.
        call_str(th, m, "sleep", &[timeout])
    };
    remove_waiter(s, "__waiters", waiter);
    r
}
fn cv_signal(th: &mut Thread, s: Value, all: bool) -> R {
    let w = iv(s, "__waiters");
    if !is_array(w) {
        return Ok(s);
    }
    while !ary_ref(w).is_empty() {
        let _g = root_scope();
        let entry = root(ary(w).remove(0));
        let e = ary_ref(entry);
        if e.len() == 1 {
            // Monitor#wait_for_cond waits on a notification flag.
            ary_set(entry, 0, Value::TRUE);
        } else if e[3].is_nil() {
            set(e[0], "__wakeup", Value::TRUE);
        } else {
            call_str(th, e[3], "unblock", &[e[1], e[2]])?;
        }
        if !all {
            break;
        }
    }
    Ok(s)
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
    let args = if is_array(arg) { ary_ref(arg).to_vec() } else { vec![arg] };
    let kw = iv(coro_current(), "__fkw").truthy();
    let r = call_proc_kw(th, data, &args, Value::NIL, kw);
    let p = th.pending();
    if r.is_err() && is_internal(p, INT_THROW) && rthrow(p).kind == THROW_FIBER_KILL {
        // Only a Fiber#kill ends here. A Thread#kill keeps unwinding.
        let value = rthrow(p).val;
        th.clear_pending();
        return Ok(value);
    }
    r
}
fn fiber_error_cls() -> Value {
    const_get_own(vm().c.object, intern("FiberError")).unwrap()
}
fn check_fiber(th: &mut Thread, f: Value) -> R<()> {
    if iv(f, "__fthread").is_nil() {
        return Err(th.raise(fiber_error_cls(), "uninitialized fiber"));
    }
    Ok(())
}
fn check_fiber_thread(th: &mut Thread, f: Value) -> R<()> {
    check_fiber(th, f)?;
    let owner = iv(f, "__fthread");
    if owner.truthy() && owner != current() {
        return Err(th.raise(fiber_error_cls(), "fiber called across threads"));
    }
    Ok(())
}
fn fiber_alive(f: Value) -> bool {
    if coro_payload(f).is_some() {
        return coro_alive(f);
    }
    let t = iv(f, "__fthread");
    t == main_thread_obj() || (t.truthy() && sched_alive(ctx_of(t)))
}
/// A resume establishes a pair until yield or termination. Transfers leave
/// these links intact, so a fiber may transfer away and back before yielding.
fn link_resume(parent: Value, child: Value) {
    set(parent, "__resuming", child);
    set(child, "__prev", parent);
    set(child, "__yielding", Value::FALSE);
}
fn unlink_resume(f: Value) -> Value {
    let parent = iv(f, "__prev");
    if parent.truthy() {
        set(parent, "__resuming", Value::NIL);
        set(f, "__prev", Value::NIL);
    }
    parent
}
fn resumed_leaf(mut f: Value) -> Value {
    loop {
        let child = iv(f, "__resuming");
        if child.is_nil() {
            return f;
        }
        f = child;
    }
}
fn fiber_incoming(th: &mut Thread, f: Value, value: Value) -> R {
    let e = iv(f, "__fraise");
    if !e.is_nil() {
        set(f, "__fraise", Value::NIL);
    }
    if iv(f, "__fkill").truthy() {
        th.head.pending = throw_new(THROW_FIBER_KILL, std::ptr::null_mut(), Value::NIL, Value::NIL, value);
        return Err(Exc);
    }
    if !e.is_nil() {
        // A kill of an ancestor forwards a bare raise to its innermost child.
        let e = if e == Value::FALSE { crate::kernel::make_exception(th, &[])? } else { e };
        return Err(raise_in_context(th, e));
    }
    Ok(value)
}
/// Drive Ruby fibers from the thread's root stack (or an external
/// Enumerator's stack). The VM's coroutine resumer stays the driver even
/// as Ruby-level resume chains diverge. Requests live on the suspended
/// fiber, keeping both endpoints visible to GC across scheduler switches.
fn fiber_switch(th: &mut Thread, mut to: Value, mut value: Value) -> R {
    let here = fiber_current();
    if iv(here, "__managed").truthy() {
        set(here, "__switch_to", to);
        let r = coro_yield(th, value)?;
        return fiber_incoming(th, here, r);
    }
    loop {
        if to == here {
            return fiber_incoming(th, here, value);
        }
        let _g = root_scope();
        root(to);
        root(value);
        let result = coro_resume(th, to, value);
        if coro_alive(to) {
            value = result?;
            let next = iv(to, "__switch_to");
            if next.truthy() {
                set(to, "__switch_to", Value::NIL);
                to = next;
                continue;
            }
            // An Enumerator's native body can yield directly.
            set(to, "__yielding", Value::TRUE);
        }
        let prev = unlink_resume(to);
        // cont.c return_fiber(true) follows the resume chain from the
        // root when a fiber entered only by transfer reaches its end.
        to = if prev.is_nil() { resumed_leaf(here) } else { prev };
        match result {
            Ok(v) => value = v,
            Err(_) => {
                let e = root(th.clear_pending());
                set(to, "__fraise", e);
                value = Value::NIL;
            }
        }
    }
}
fn fiber_args(th: &mut Thread, f: Value, a: &[Value]) -> Value {
    let kw = th.take_kw();
    if coro_state(f) == Some(CoroState::Created) {
        set(f, "__fkw", bool_v(kw));
        ary_new(a.to_vec())
    } else {
        pack(a)
    }
}
fn f_resume(th: &mut Thread, f: Value, a: &[Value], _b: Value) -> R {
    check_fiber_thread(th, f)?;
    let here = fiber_current();
    if !fiber_alive(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to resume a terminated fiber"));
    }
    if f == here {
        return Err(th.raise(fiber_error_cls(), "attempt to resume the current fiber"));
    }
    if iv(f, "__prev").truthy() {
        return Err(th.raise(fiber_error_cls(), "attempt to resume a resumed fiber (double resume)"));
    }
    if iv(f, "__resuming").truthy() || coro_in_chain(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to resume a resuming fiber"));
    }
    if coro_state(f) != Some(CoroState::Created) && !fiber_yielding(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to resume a transferring fiber"));
    }
    let value = fiber_args(th, f, a);
    link_resume(here, f);
    fiber_switch(th, f, value)
}
fn fiber_yielding(f: Value) -> bool {
    iv(f, "__yielding").truthy() || (!iv(f, "__managed").truthy() && coro_state(f) == Some(CoroState::Suspended))
}
fn f_transfer(th: &mut Thread, f: Value, a: &[Value], _b: Value) -> R {
    check_fiber_thread(th, f)?;
    if f == fiber_current() {
        return Ok(pack(a));
    }
    if iv(f, "__resuming").truthy() || coro_in_chain(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to transfer to a resuming fiber"));
    }
    if fiber_yielding(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to transfer to a yielding fiber"));
    }
    if !fiber_alive(f) {
        return Err(th.raise(fiber_error_cls(), "dead fiber called"));
    }
    let value = fiber_args(th, f, a);
    fiber_switch(th, f, value)
}
fn f_kill(th: &mut Thread, f: Value, _a: &[Value], _b: Value) -> R {
    check_fiber_thread(th, f)?;
    if iv(f, "__fkill").truthy() {
        return Ok(Value::FALSE);
    }
    set(f, "__fkill", Value::TRUE);
    match coro_state(f) {
        Some(CoroState::Created) => coro_cancel_created(f),
        Some(CoroState::Done) => {}
        None => return t_kill(th, current(), &[], Value::NIL).map(|_| f),
        _ if f == fiber_current() => return fiber_incoming(th, f, Value::NIL),
        _ => {
            fiber_raise_into(th, f, Value::FALSE)?;
        }
    }
    Ok(f)
}
fn f_initialize(th: &mut Thread, f: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    if kw.is_some() {
        check_args(th, &a, 0, 0)?;
    }
    check_keywords(th, kw, &["blocking", "pool", "storage"])?;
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
    let storage = initial_storage(th, given)?;
    if iv(f, "__fthread").truthy() {
        return Err(th.runtime_error("cannot initialize twice"));
    }
    coro_initialize(th, f, fiber_body, b)?;
    set(f, "__managed", Value::TRUE);
    set(f, "__blocking", bool_v(blocking));
    set(f, "__fthread", current());
    if is_hash(storage) {
        set(f, "__fstore", storage);
    }
    // Fiber#inspect shows where the block was written ("#<Fiber:0x... file:line (created)>")
    let meta = rproc(b).meta;
    if !meta.is_null() {
        set(f, "__floc", str_from(format!("{}:{}", meta_file(meta), unsafe { (*meta).line })));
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
    // eval.c rb_exception_setup: use the caller's $!, even when it is
    // nil, and a bare raise here always constructs an empty RuntimeError.
    if cause.is_some() && a.is_empty() {
        return Err(th.arg_error("only cause is given with no arguments"));
    }
    check_args(th, &a, 0, 3)?;
    let mut e = if a.is_empty() { exc_new(vm().c.runtime_error, "") } else { crate::kernel::make_exception(th, &a)? };
    let mut c = cause.unwrap_or(th.errinfo);
    if c == e {
        c = Value::NIL;
    }
    if cause.is_some() && !c.is_nil() {
        if !is_exception(c) {
            return Err(th.type_error("exception object expected"));
        }
        let mut x = c;
        let mut seen = std::collections::HashSet::new();
        while is_exception(x) {
            if x == e || !seen.insert(x.0) {
                return Err(th.arg_error("circular causes"));
            }
            x = ivar_get(x, sym::IV_CAUSE);
        }
    }
    if is_frozen(e) {
        e = crate::kernel::obj_dup(th, e)?;
    }
    ivar_set_raw(e, sym::IV_CAUSE, c);
    Ok(e)
}
fn fiber_raise_into(th: &mut Thread, fiber: Value, exception: Value) -> R {
    check_fiber_thread(th, fiber)?;
    let f = resumed_leaf(fiber);
    let here = fiber_current();
    if f == here {
        let e = if exception == Value::FALSE { crate::kernel::make_exception(th, &[])? } else { exception };
        return Err(raise_in_context(th, e));
    }
    if coro_state(f) == Some(CoroState::Created) {
        return Err(th.raise(fiber_error_cls(), "cannot raise exception on unborn fiber"));
    }
    if !fiber_alive(f) {
        return Err(th.raise(fiber_error_cls(), "attempt to resume a terminated fiber"));
    }
    if fiber_yielding(f) {
        link_resume(here, f);
    }
    set(f, "__fraise", exception);
    fiber_switch(th, f, Value::NIL)
}
fn f_raise(th: &mut Thread, f: Value, a: &[Value], _b: Value) -> R {
    let e = raise_args_exc(th, a)?;
    fiber_raise_into(th, f, e)
}
fn f_yield(th: &mut Thread, a: &[Value]) -> R {
    let f = fiber_current();
    if !iv(f, "__managed").truthy() && coro_payload(f).is_some() {
        return coro_yield(th, pack(a));
    }
    let parent = unlink_resume(f);
    if parent.is_nil() {
        return Err(th.raise(fiber_error_cls(), "attempt to yield on a not resumed fiber"));
    }
    set(f, "__yielding", Value::TRUE);
    fiber_switch(th, parent, pack(a))
}
fn root_fiber() -> Value {
    gvar_raw("$%root_fiber")
}
pub fn init() {
    let _ = TERMINATE_THREADS.set(terminate_threads);
    let _ = START_NATIVE_THREAD.set(|th, block| t_start(th, vm().c.thread, &[], block));
    let _ = RACTOR_SHAREABLE.set(ractor_shareable);
    let _ = MAKE_RACTOR_SHAREABLE.set(|th, obj, copy| {
        let obj = if copy { ractor_copy(th, obj, false)? } else { obj };
        make_shareable(th, obj)
    });
    let c = &vm().c;
    let tc = c.thread;
    let fc = define_class_under(c.object, "fatal", c.exception);
    FATAL.store(fc.0, std::sync::atomic::Ordering::Relaxed);
    let main = thread_obj(tc);
    MAIN.store(main.0, std::sync::atomic::Ordering::Relaxed);
    vm().roots.push(main);
    // Keep the same scheduler-to-Thread mapping for main as for a green
    // thread. Native calls need it without a Ruby Thread.current dispatch.
    *sched_locals(Value::NIL) = main;
    def_s(tc, "new", -1, t_new);
    def_s(tc, "start", -1, t_start);
    def_s(tc, "fork", -1, t_start);
    def_private(tc, "initialize", -1, t_initialize);
    def_s(tc, "current", 0, |_, _, _, _| Ok(current()));
    // Thread.each_caller_location(start = 1, length = nil) { |loc| } (3.2+): yields the
    // caller's Thread::Backtrace::Location objects; returns nil.
    def_s(tc, "each_caller_location", -1, |th, _, a, b| {
        let (a, kw) = kwargs(th, a);
        check_keywords(th, kw, &[])?;
        check_args(th, &a, 0, 2)?;
        if !b.truthy() {
            return Err(th.raise(vm().c.local_jump_error, "no block given"));
        }
        let total = if a.first().is_some_and(|&v| is_a(v, vm().c.range)) { backtrace(th, 1).len() } else { usize::MAX };
        let Some((start, n)) = crate::kernel::caller_range(th, &a, total)? else { return Ok(Value::NIL) };
        // streamed: a block that returns early builds only the lines it saw
        let mut left = n;
        backtrace_walk(th.head.frame, 1 + start, |l| {
            if left == 0 {
                return Ok(false);
            }
            left -= 1;
            yield1(th, b, crate::kernel::location_from_record(&l))?;
            Ok(left > 0)
        })?;
        Ok(Value::NIL)
    });
    def_s(tc, "main", 0, |_, _, _, _| Ok(thread_main()));
    let tsc = singleton_class_of(tc).unwrap();
    def_private(tsc, "__jd_current_ractor", 0, |_, _, _, _| Ok(iv(current(), "__ractor")));
    def_private(tsc, "__jd_moved_class", 0, |_, _, _, _| Ok(moved_class()));
    def_private(tsc, "__jd_ractor_copy", 2, |th, _, a, _| ractor_copy(th, a[0], a[1].truthy()));
    def_private(tsc, "__jd_ractor_shareable", 1, |_, _, a, _| Ok(bool_v(ractor_shareable(a[0]))));
    def_private(tsc, "__jd_make_shareable", 1, |th, _, a, _| make_shareable(th, a[0]));
    def_private(tsc, "__jd_ractor_setup", 2, ractor::setup);
    def_private(tsc, "__jd_ractor_proc", 3, |th, _, a, _| {
        if !is_proc(a[0]) {
            return Err(th.type_error("expected a Proc"));
        }
        let _g = root_scope();
        let p = root(proc_dup(a[0]));
        if a[2] == intern("lambda") {
            rproc(p).lambda = true;
        }
        isolate_proc(th, p, a[1], false)
    });
    def_s(tc, "pass", 0, |th, _, _, _| { sched_pass(th)?; Ok(Value::NIL) });
    def_s(tc, "stop", 0, |th, s, a, b| {
        let alone = if ractor_seen() { ary_ref(t_list(th, s, a, b)?).len() <= 1 } else { !sched_others_alive() };
        if alone {
            return Err(th.raise(vm().c.thread_error, "stopping only thread\n\tnote: use sleep to stop forever"));
        }
        let t = current();
        set(t, "__wakeup", Value::FALSE);
        sched_wait(th, &mut || iv(t, "__wakeup").truthy(), None)?;
        Ok(Value::NIL)
    });
    def_s(tc, "list", 0, t_list);
    def_s(tc, "abort_on_exception", 0, |_, c, _, _| Ok(bool_v(ivar_get(c, intern("__abort_all")).truthy())));
    def_s(tc, "abort_on_exception=", 1, |_, c, a, _| { ivar_set_raw(c, intern("__abort_all"), a[0]); Ok(a[0]) });
    def_s(tc, "report_on_exception", 0, |_, _, _, _| { let v = iv(vm().c.thread, "__report_all"); Ok(bool_v(v.is_nil() || v.truthy())) });
    def_s(tc, "report_on_exception=", 1, |_, _, a, _| { set(vm().c.thread, "__report_all", bool_v(a[0].truthy())); Ok(a[0]) });
    // compat11: Thread.ignore_deadlock accessor; Thread.allocate raises (rb_undef_alloc_func)
    def_s(tc, "ignore_deadlock", 0, |_, c, _, _| Ok(bool_v(ivar_get(c, intern("__ignore_deadlock")).truthy())));
    def_s(tc, "ignore_deadlock=", 1, |_, c, a, _| { ivar_set_raw(c, intern("__ignore_deadlock"), a[0]); Ok(a[0]) });
    def_s(tc, "allocate", 0, |th, c, _, _| Err(th.type_error(format!("allocator undefined for {}", class_name(c)))));
    def_s(tc, "handle_interrupt", 1, |th, _, a, b| {
        if b.is_nil() {
            return Err(th.arg_error("block is needed."));
        }
        let mask = expect_hash(th, a[0])?;
        sched_handle_interrupt(th, mask, b)
    });
    def_s(tc, "pending_interrupt?", -1, |th, _, a, b| t_pending(th, current(), a, b));
    def(tc, "pending_interrupt?", -1, t_pending);
    def(tc, "join", -1, t_join);
    def(tc, "value", 0, t_value);
    def(tc, "alive?", 0, |th, s, _, _| { spin_yield(th, s)?; let st = t_status_v(s); Ok(bool_v(st.truthy())) });
    def(tc, "stop?", 0, |_, s, _, _| { let st = t_status_v(s); Ok(bool_v(!st.truthy() || (is_string(st) && str_lossy(st) == "sleep"))) });
    def(tc, "status", 0, |th, s, _, _| { spin_yield(th, s)?; Ok(t_status_v(s)) });
    def(tc, "[]", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; Ok(hash_get(th, tlocals(s), k)?.unwrap_or(Value::NIL)) });
    def(tc, "[]=", 2, |th, s, a, _| {
        let k = tl_key(th, a[0])?;
        tl_frozen(th, s)?;
        if a[1].is_nil() {
            hash_delete(th, tlocals(s), k)?;
        } else {
            hash_set(th, tlocals(s), k, a[1])?;
        }
        Ok(a[1])
    });
    def(tc, "fetch", -1, |th, s, a, b| { if a.is_empty() || a.len() > 2 { return Err(raise_argc(th, a.len(), 1, 2isize)); } let k = tl_key(th, a[0])?; match hash_get(th, tlocals(s), k)? { Some(v) => Ok(v), None if b.truthy() => { if a.len() > 1 { crate::kernel::warn_at_caller(th, "block supersedes default value argument", false)?; } yield1(th, b, k) } None if a.len() > 1 => Ok(a[1]), None => { let e = exc_new(vm().c.key_error, &format!("key not found: {}", inspect_str(th, k)?)); Err(raise_value(th, e)) } } });
    def(tc, "key?", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; Ok(bool_v(hash_get(th, tlocals(s), k)?.is_some())) });
    def(tc, "keys", 0, |th, s, _, _| call_str(th, tlocals(s), "keys", &[]));
    def(tc, "thread_variable_get", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; let h = iv(s, "__tvars"); if !is_hash(h) { return Ok(Value::NIL); } Ok(hash_get(th, h, k)?.unwrap_or(Value::NIL)) });
    def(tc, "thread_variable_set", 2, |th, s, a, _| { let k = tl_key(th, a[0])?; tl_frozen(th, s)?; let mut h = iv(s, "__tvars"); if !is_hash(h) { h = hash_new(); set(s, "__tvars", h); } hash_set(th, h, k, a[1])?; Ok(a[1]) });
    // Ruby 4.0 keeps nil-valued entries in #thread_variables, but tests the value here.
    def(tc, "thread_variable?", 1, |th, s, a, _| { let k = tl_key(th, a[0])?; let h = iv(s, "__tvars"); Ok(bool_v(is_hash(h) && hash_get(th, h, k)?.is_some_and(|v| !v.is_nil()))) });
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
            let enc = crate::string::enc_info(str_enc(a[0]));
            if !enc.ascii {
                return Err(th.arg_error(format!("ASCII incompatible encoding ({})", enc.name)));
            }
            if !is_frozen(a[0]) {
                a[0] = freeze(str_from_vec(str_bytes(a[0]).to_vec(), str_enc(a[0])));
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
    def(tc, "report_on_exception", 0, |_, s, _, _| Ok(iv(s, "__report")));
    def(tc, "report_on_exception=", 1, |_, s, a, _| { set(s, "__report", bool_v(a[0].truthy())); Ok(a[0]) });
    def(tc, "abort_on_exception", 0, |_, s, _, _| Ok(bool_v(iv(s, "__abort").truthy())));
    def(tc, "abort_on_exception=", 1, |_, s, a, _| { set(s, "__abort", a[0]); Ok(a[0]) });
    def(tc, "kill", 0, t_kill);
    def(tc, "exit", 0, t_kill);
    def(tc, "terminate", 0, t_kill);
    // Thread.exit / Thread.kill(thread) (puma ThreadPool#trim_thread)
    def_s(tc, "exit", 0, |th, _, _, b| { let t = current(); t_kill(th, t, &[], b) });
    def_s(tc, "kill", 1, |th, _, a, b| t_kill(th, a[0], &[], b));
    def(tc, "raise", -1, t_raise);
    def(tc, "wakeup", 0, t_wakeup);
    def(tc, "run", 0, |th, s, a, b| { t_wakeup(th, s, a, b)?; sched_pass(th)?; Ok(s) });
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
    set(main, "__group", tg_default);
    def(tc, "group", 0, |_, s, _, _| Ok(iv(s, "__group")));
    def(tg, "add", 1, tg_add);
    def(tg, "enclosed?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__enclosed").truthy())));
    def(tg, "enclose", 0, |_, s, _, _| { set(s, "__enclosed", Value::TRUE); Ok(s) });
    def(tg, "list", 0, |th, s, _, _| { let all = call(th, vm().c.thread, intern("list"), &[])?; let out = ary_new(vec![]); for t in ary_ref(all).to_vec() { let g = call(th, t, intern("group"), &[])?; if g == s { ary_push(out, t); } } Ok(out) });
    // Thread#backtrace / #backtrace_locations(start = 0, length = nil | range) (CRuby
    // rb_thread_backtrace_m / _locations_m; for the current thread the first entry is the
    // call itself) (compat7: core/thread/backtrace{,_locations}_spec)
    fn thread_bt(th: &mut Thread, s: Value, a: &[Value], locs: bool) -> R {
        let lines = if s == current() {
            backtrace_records(th.head.frame, 0)
        } else {
            let ctx = ctx_of(s);
            if s != main_thread_obj() && !sched_alive(ctx) {
                return Ok(Value::NIL);
            }
            backtrace_records(coro_saved_frame(sched_active_coro(ctx)), 0)
        };
        bt_slice(th, lines, a, locs)
    }
    fn fiber_bt(th: &mut Thread, s: Value, a: &[Value], locs: bool) -> R {
        check_fiber(th, s)?;
        if !fiber_alive(s) {
            // Like a newly created fiber, a terminated fiber has an
            // execution context with an empty Ruby stack.
            return bt_slice(th, Vec::new(), a, locs);
        }
        let lines = if s == fiber_current() {
            backtrace_records(th.head.frame, 0)
        } else {
            let ctx = if coro_payload(s).is_some() { s } else { ctx_of(iv(s, "__fthread")) };
            backtrace_records(coro_saved_frame(ctx), 0)
        };
        bt_slice(th, lines, a, locs)
    }
    fn bt_slice(th: &mut Thread, lines: Vec<TraceLine>, a: &[Value], locs: bool) -> R {
        let r = if a.is_empty() { Some((0, usize::MAX)) } else { crate::kernel::caller_range(th, a, lines.len())? };
        let Some((start, n)) = r else { return Ok(Value::NIL) };
        if start > lines.len() {
            return Ok(Value::NIL);
        }
        let _g = root_scope();
        let out = root(ary_new(vec![]));
        for l in lines.iter().skip(start).take(n) {
            let v = if locs { crate::kernel::location_from_record(l) } else { str_from(&l.line) };
            ary_push(out, v);
        }
        Ok(out)
    }
    def(tc, "backtrace", -1, |th, s, a, _| thread_bt(th, s, a, false));
    def(tc, "backtrace_locations", -1, |th, s, a, _| thread_bt(th, s, a, true));
    def(tc, "native_thread_id", 0, t_native_id);
    def(tc, "inspect", 0, |_, s, _, _| { let x = t_inspect_str(s); let e = if x.is_ascii() { ENC_BINARY } else { ENC_UTF8 }; Ok(str_from_vec(x.into_bytes(), e)) });
    def(tc, "to_s", 0, |_, s, _, _| { let x = t_inspect_str(s); let e = if x.is_ascii() { ENC_BINARY } else { ENC_UTF8 }; Ok(str_from_vec(x.into_bytes(), e)) });
    // Mutex
    let mc = define_class_under(tc, "Mutex", c.object);
    const_set(c.object, intern("Mutex"), mc);
    def(mc, "lock", 0, |th, s, _, _| mutex_lock(th, s));
    def(mc, "unlock", 0, |th, s, _, _| mutex_unlock(th, s));
    def(mc, "try_lock", 0, |_, s, _, _| { if iv(s, "__owner").truthy() { return Ok(Value::FALSE); } mutex_acquire(s, current()); Ok(Value::TRUE) });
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
    def(mc, "sleep", -1, mutex_sleep);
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
        // Release all levels and restore them before delivering interrupts.
        let count = iv(s, "__count");
        let dl = deadline_of(th, Some(a[1]))?;
        let cond = a[0];
        let _g = root_scope();
        let token = root(ary_new(vec![Value::FALSE]));
        add_waiter(cond, "__waiters", token);
        set(s, "__owner", Value::NIL);
        let r = sched_wait(th, &mut || ary_ref(token)[0].truthy(), dl);
        remove_waiter(cond, "__waiters", token);
        let pending = root(th.clear_pending());
        sched_uninterruptible(th, |th| sched_wait(th, &mut || !iv(s, "__owner").truthy(), None))?;
        set(s, "__owner", current());
        set(s, "__count", count);
        th.head.pending = pending;
        let ok = r?;
        sched_check_interrupt(th, true)?;
        Ok(bool_v(ok))
    });
    vm().builtin_features.insert("monitor.so".into(), |_| Ok(()));
    // Queue / SizedQueue
    let qc = define_class_under(tc, "Queue", c.object);
    const_set(c.object, intern("Queue"), qc);
    undef_method(qc, sym::INITIALIZE_COPY);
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
        } else {
            set(s, "__q", ary_new(vec![]));
        }
        Ok(s)
    });
    for (n, ar, f) in [
        ("push", 1, q_push as RFn),
        ("<<", 1, q_push),
        ("enq", 1, q_push),
        ("pop", -1, q_pop),
        ("shift", -1, q_pop),
        ("deq", -1, q_pop),
        ("size", 0, |th, s, _, _| Ok(usz(ary_ref(q_items(th, s)?).len()))),
        ("length", 0, |th, s, _, _| Ok(usz(ary_ref(q_items(th, s)?).len()))),
        ("empty?", 0, |th, s, _, _| Ok(bool_v(ary_ref(q_items(th, s)?).is_empty()))),
        ("clear", 0, |th, s, _, _| { ary(q_items(th, s)?).clear(); unblock_waiters(th, s, "__fpush", usize::MAX)?; Ok(s) }),
        ("close", 0, queue_close),
        ("marshal_dump", 0, undumpable),
        ("closed?", 0, |_, s, _, _| Ok(bool_v(iv(s, "__closed").truthy()))),
        ("num_waiting", 0, |_, s, _, _| Ok(fix(q_waiting(s, 0)))),
        ("freeze", 0, |th, s, _, _| { let n = class_name(obj_class(s)); Err(th.type_error(format!("cannot freeze #<{}:0x{:016x}>", n, s.0))) }),
    ] {
        def(qc, n, ar, f);
    }
    let sq = define_class_under(tc, "SizedQueue", qc);
    const_set(c.object, intern("SizedQueue"), sq);
    for name in ["push", "<<", "enq"] {
        def(sq, name, -1, sq_push);
    }
    def_private(sq, "initialize", 1, |th, s, a, _| {
        let n = expect_int(th, a[0])?;
        if n <= 0 {
            return Err(th.arg_error("queue size must be positive"));
        }
        set(s, "__q", ary_new(vec![]));
        set(s, "__max", fix(n));
        Ok(s)
    });
    def(sq, "max", 0, |_, s, _, _| Ok(fix(q_max(s))));
    def(sq, "max=", 1, |th, s, a, _| {
        let n = expect_int(th, a[0])?;
        if n <= 0 {
            return Err(th.arg_error("queue size must be positive"));
        }
        let prev = q_max(s);
        set(s, "__max", fix(n));
        if n > prev {
            unblock_waiters(th, s, "__fpush", (n - prev) as usize)?;
        }
        Ok(a[0])
    });
    let cv = define_class_under(tc, "ConditionVariable", c.object);
    const_set(c.object, intern("ConditionVariable"), cv);
    let sync = [qc, mc, tg, cv];
    vm().roots.extend(sync);
    let _ = SYNC_CLASSES.set(sync);
    undef_method(cv, sym::INITIALIZE_COPY);
    def(cv, "marshal_dump", 0, undumpable);
    def(cv, "wait", -1, cv_wait);
    def(cv, "signal", 0, |th, s, _, _| cv_signal(th, s, false));
    def(cv, "broadcast", 0, |th, s, _, _| cv_signal(th, s, true));
    vm().builtin_features.insert("thread".into(), |_| Ok(()));
    // Fiber
    let fib = define_class("Fiber", c.object);
    if const_get_own(c.object, intern("FiberError")).is_none() {
        define_class("FiberError", c.standard_error);
    }
    cdata(fib).alloc = Some(|_, class| Ok(coro_alloc(class)));
    let main_fiber = coro_alloc(fib);
    set(main_fiber, "__fthread", main);
    gvar_define("$%root_fiber", main_fiber, None, None);
    def_private(fib, "initialize", -1, f_initialize);
    def_s(fib, "yield", -1, |th, _, a, _| f_yield(th, a));
    def(fib, "raise", -1, f_raise);
    def(fib, "kill", 0, f_kill);
    def_s(fib, "current", 0, |_, _, _, _| Ok(fiber_current()));
    def_s(fib, "[]", 1, |th, _, a, _| {
        let k = storage_key(th, a[0])?;
        let h = fiber_storage();
        if h.is_nil() {
            return Ok(Value::NIL);
        }
        Ok(hash_get(th, h, k)?.unwrap_or(Value::NIL))
    });
    def_s(fib, "[]=", 2, |th, _, a, _| {
        let k = storage_key(th, a[0])?;
        let mut h = fiber_storage();
        if h.is_nil() {
            if a[1].is_nil() {
                return Ok(Value::NIL);
            }
            h = hash_new();
            fiber_storage_replace(h);
        }
        if a[1].is_nil() {
            return Ok(hash_delete(th, h, k)?.unwrap_or(Value::NIL));
        }
        hash_set(th, h, k, a[1])?;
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
        let kw = th.take_kw();
        call_kw(th, s, intern("fiber"), a, b, kw)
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
    def(fib, "resume", -1, f_resume);
    def(fib, "transfer", -1, f_transfer);
    def(fib, "alive?", 0, |th, s, _, _| { check_fiber(th, s)?; Ok(bool_v(fiber_alive(s))) });
    def(fib, "backtrace", -1, |th, s, a, _| fiber_bt(th, s, a, false));
    def(fib, "backtrace_locations", -1, |th, s, a, _| fiber_bt(th, s, a, true));
    def(fib, "blocking?", 0, |th, s, _, _| { check_fiber(th, s)?; Ok(bool_v(fiber_blocking(s))) });
    def(fib, "storage", 0, |th, s, _, _| {
        if s != fiber_current() {
            return Err(th.arg_error("Fiber storage can only be accessed from the Fiber it belongs to"));
        }
        crate::kernel::obj_dup(th, fiber_storage())
    });
    def(fib, "storage=", 1, |th, s, a, _| {
        if s != fiber_current() {
            return Err(th.arg_error("Fiber storage can only be accessed from the Fiber it belongs to"));
        }
        if crate::kernel::warning_enabled("experimental") {
            crate::kernel::warn_at_caller(th, "Fiber#storage= is experimental and may be removed in the future!", false)?;
        }
        check_storage(th, a[0])?;
        fiber_storage_replace(crate::kernel::obj_dup(th, a[0])?);
        Ok(a[0])
    });
    // a root fiber (main thread's or a Thread's, no coroutine of its own) is "resumed"
    def(fib, "inspect", 0, |th, s, _, _| {
        check_fiber(th, s)?;
        let st = if iv(s, "__resuming").truthy() {
            "suspended by resuming"
        } else {
            match coro_state(s) {
                Some(CoroState::Created) => "created",
                Some(CoroState::Suspended) => "suspended",
                _ if !fiber_alive(s) => "terminated",
                _ if s != fiber_current() && iv(s, "__fthread") == current() => "suspended",
                _ => "resumed",
            }
        };
        let loc = iv(s, "__floc");
        let loc = if is_string(loc) { format!(" {}", str_lossy(loc)) } else { String::new() };
        Ok(str_from(format!("#<{}:0x{:016x}{} ({})>", class_name(obj_class(s)), s.0, loc, st)))
    });
    let _ = alias_method(main_thread(), fib, intern("to_s"), intern("inspect"));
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
        r = coro_alloc(fc);
        set(r, "__fthread", t);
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
        let _roots = root_scope();
        let (io, generation) = crate::io::scheduler_io(fd, ev & 0x4 != 0);
        root(io);
        let mut want = 0i64;
        if ev & 0x1 != 0 { want |= 1; }
        if ev & 0x2 != 0 { want |= 2; }
        if ev & 0x4 != 0 { want |= 4; }
        let t = match dl {
            Some(d) => float_new(d.saturating_duration_since(Instant::now()).as_secs_f64()),
            None => Value::NIL,
        };
        let got = call_str(th, sch, "io_wait", &[io, fix(want), t])?;
        if crate::io::scheduler_io_changed(io, fd, &generation) {
            return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
        }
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
    let ctx = ctx_of(t);
    let c = sched_active_coro(ctx);
    if !c.is_nil() && c != ctx {
        let mut h = iv(c, "__flocals");
        if !is_hash(h) {
            h = hash_new();
            set(c, "__flocals", h);
        }
        return h;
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
    for (k, _) in hash_pairs(v) {
        if !is_symbol(k) {
            let cn = class_name(obj_class(k));
            return Err(th.type_error(format!("wrong argument type {} (expected Symbol)", cn)));
        }
    }
    Ok(())
}
fn initial_storage(th: &mut Thread, given: Option<Value>) -> R {
    let h = match given {
        Some(v) if v != Value::TRUE => {
            check_storage(th, v)?;
            v
        }
        _ => fiber_storage(),
    };
    if is_hash(h) { crate::kernel::obj_dup(th, h) } else { Ok(Value::NIL) }
}
pub fn fiber_inherit_storage(th: &mut Thread, f: Value, given: Option<Value>) -> R<()> {
    let h = initial_storage(th, given)?;
    set(f, "__fthread", current());
    if is_hash(h) {
        set(f, "__fstore", h);
    }
    Ok(())
}
/// The root fiber uses its Thread as storage owner. Keep storage nil until
/// the first assignment, including when a newly created fiber inherits nil.
fn fiber_storage_replace(h: Value) {
    set(inner_fiber().unwrap_or_else(current), "__fstore", h);
}
fn fiber_storage() -> Value {
    iv(inner_fiber().unwrap_or_else(current), "__fstore")
}
