//! Ruby-visible Ractor and Port handles. All mutable state lives in traced
//! payloads. A handle never gives Ruby code access to the inbox, backing
//! Thread, private locals or a result before it has claimed the succession.
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

struct Classes {
    actor: Value,
    port: Value,
    main: Value,
}
static CLASSES: OnceLock<Classes> = OnceLock::new();
static NEXT_ID: AtomicUsize = AtomicUsize::new(2);
static LIVE: AtomicUsize = AtomicUsize::new(1);

struct Actor {
    id: usize,
    name: Value,
    location: Value,
    default_port: Value,
    next_port: usize,
    locals: Value,
    stdio: [Value; 3],
    lock: Value,
    monitors: Vec<Value>,
    done: bool,
    failed: bool,
    result: Value,
    successor: Value,
}
impl Payload for Actor {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.name);
        v.visit_slot(&mut self.location);
        v.visit_slot(&mut self.default_port);
        v.visit_slot(&mut self.locals);
        for io in &mut self.stdio {
            v.visit_slot(io);
        }
        v.visit_slot(&mut self.lock);
        v.visit_slot(&mut self.result);
        v.visit_slot(&mut self.successor);
        for port in &mut self.monitors {
            v.visit_slot(port);
        }
    }
}

struct Port {
    id: usize,
    owner: Value,
    closed: bool,
    messages: VecDeque<Value>,
}
impl Payload for Port {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.owner);
        for msg in &mut self.messages {
            v.visit_slot(msg);
        }
    }
}

pub(super) fn handle(v: Value) -> bool {
    is_kind(v, Kind::Data) && (typed::<Actor>(v).is_some() || typed::<Port>(v).is_some())
}
pub(super) fn id(handle: Value) -> usize {
    typed::<Actor>(handle).unwrap().id
}
fn actor(th: &mut Thread, v: Value) -> R<&'static mut Actor> {
    typed::<Actor>(v).ok_or_else(|| th.type_error("expected a Ractor"))
}
fn port(th: &mut Thread, v: Value) -> R<&'static mut Port> {
    typed::<Port>(v).ok_or_else(|| th.type_error("expected Ractor::Port"))
}
fn me() -> Value {
    let local = iv(current(), "__ractor");
    if local.is_nil() { CLASSES.get().unwrap().main } else { local }
}
// Thread.new and Fibers retain the Ractor handle even with separate
// thread/fiber storage. The main Ractor uses the ordinary VM globals.
pub(crate) fn ractor_stdio(index: usize) -> Option<Value> {
    if sched_current().is_nil() { return None; }
    let handle = iv(current(), "__ractor");
    Some(typed::<Actor>(handle)?.stdio[index])
}
pub(crate) fn ractor_set_stdio(index: usize, value: Value) -> bool {
    if sched_current().is_nil() { return false; }
    let handle = iv(current(), "__ractor");
    let Some(state) = typed::<Actor>(handle) else { return false };
    set_field(handle, &mut state.stdio[index], value);
    true
}
fn new_actor(cls: Value, id: usize, name: Value, location: Value) -> Value {
    let _g = root_scope();
    let locals = root(hash_new());
    let lock = root(new_object(SYNC_CLASSES.get().unwrap()[1]));
    let stdio = if id == 1 {
        [Value::NIL; 3]
    } else {
        // The standard streams must exist before :thread_begin can run.
        crate::io::standard_streams()
    };
    let state = Actor {
        id, name, location, default_port: Value::NIL, next_port: 1,
        locals, stdio, lock, monitors: Vec::new(), done: false, failed: false,
        result: Value::NIL, successor: Value::NIL,
    };
    typed_new(cls, Kind::Data, Box::new(state))
}
fn new_port(cls: Value, owner: Value, id: usize) -> Value {
    let state = Port { id, owner, closed: false, messages: VecDeque::new() };
    freeze(typed_new(cls, Kind::Data, Box::new(state)))
}
fn alloc_port(th: &mut Thread, cls: Value) -> R {
    let owner = me();
    let state = actor(th, owner)?;
    let id = state.next_port;
    state.next_port += 1;
    Ok(new_port(cls, owner, id))
}
fn default_port(th: &mut Thread, s: Value, _: &[Value], _: Value) -> R {
    let old = actor(th, s)?.default_port;
    if !old.is_nil() {
        return Ok(old);
    }
    let p = new_port(CLASSES.get().unwrap().port, s, 0);
    set_field(s, &mut actor(th, s)?.default_port, p);
    Ok(p)
}

fn is_closed(s: Value) -> bool {
    let Some(p) = typed::<Port>(s) else { return true };
    p.closed || typed::<Actor>(p.owner).is_none_or(|r| r.done)
}
fn closed_error(th: &mut Thread) -> Exc {
    th.raise(ractor_error_class("ClosedError"), "The port was already closed")
}
fn send(th: &mut Thread, s: Value, msg: Value, moving: bool) -> R {
    port(th, s)?;
    if is_closed(s) {
        return Err(closed_error(th));
    }
    let _g = root_scope();
    let copy = root(ractor_copy(th, msg, moving)?);
    // A clone hook may have switched threads or closed the destination.
    if is_closed(s) {
        return Err(closed_error(th));
    }
    port(th, s)?.messages.push_back(copy);
    wb(s, copy);
    unblock_waiters(th, s, "__fwait", 1)?;
    Ok(s)
}
fn close(th: &mut Thread, s: Value, _: &[Value], _: Value) -> R {
    if port(th, s)?.owner != me() {
        return Err(th.raise(ractor_error_class("Error"), "closing port by other ractors is not allowed"));
    }
    port(th, s)?.closed = true;
    unblock_waiters(th, s, "__fwait", usize::MAX)?;
    Ok(s)
}
fn ready(p: Value) -> bool {
    typed::<Port>(p).is_some_and(|p| !p.messages.is_empty() || p.closed)
}
/// Test readiness and remove a message in the same turn. An empty closed
/// port is distinguished from a queued nil or false.
fn receive(th: &mut Thread, ports: &[Value], blocker: Value) -> R<(usize, Value)> {
    if ports.is_empty() {
        return Err(th.arg_error("expected ports"));
    }
    let owner = me();
    for &p in ports {
        if port(th, p)?.owner != owner {
            return Err(th.raise(ractor_error_class("Error"), "only allowed from the creator Ractor of this port"));
        }
    }
    let sch = current_scheduler();
    loop {
        if let Some(i) = ports.iter().position(|&p| ready(p)) {
            let msg = port(th, ports[i])?.messages.pop_front().ok_or_else(|| closed_error(th))?;
            return Ok((i, msg));
        }
        if sch.is_nil() {
            sched_wait(th, &mut || ports.iter().any(|&p| ready(p)), None)?;
        } else {
            let _g = root_scope();
            let waiter = root(ary_new(vec![fiber_current(), sch]));
            for &p in ports {
                add_waiter(p, "__fwait", waiter);
            }
            let r = call_str(th, sch, "block", &[blocker, Value::NIL]);
            for &p in ports {
                remove_waiter(p, "__fwait", waiter);
            }
            r?;
        }
    }
}
fn select(th: &mut Thread, _: Value, args: &[Value], _: Value) -> R {
    if !is_array(args[0]) {
        return Err(th.arg_error("expected ports"));
    }
    let _g = root_scope();
    let ports = ary_ref(args[0]).to_vec();
    root_all(&ports);
    let (i, msg) = receive(th, &ports, args[0])?;
    root(msg);
    Ok(ary_new(vec![usz(i), msg]))
}

fn start(th: &mut Thread, _: Value, args: &[Value], _: Value) -> R {
    let Some(cls) = CLASSES.get() else { return Err(th.type_error("Ractor is not initialized")) };
    if !args[..2].iter().all(|&v| v.is_nil() || is_string(v) && is_frozen(v)) {
        return Err(th.type_error("expected a frozen name and source location"));
    }
    if !is_array(args[2]) || !is_proc(args[3]) {
        return Err(th.type_error("expected an Array and a Proc"));
    }
    let _g = root_scope();
    // Enforce isolation and transfer in the same operation as scheduling.
    // Even a reflective call cannot substitute a block with outer references.
    let block = root(proc_dup(args[3]));
    isolate_proc(th, block, Value::NIL, true)?;
    if !RACTOR_SEEN.swap(true, Ordering::Relaxed) {
        vm().const_serial += 1;
    }
    let mut argv = ary_ref(args[2]).to_vec();
    root_all(&argv);
    for arg in &mut argv {
        *arg = root(ractor_copy(th, *arg, false)?);
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let handle = root(new_actor(cls.actor, id, args[0], args[1]));
    let target = singleton_class_of(handle).unwrap_or(cls.actor);
    let body = root(crate::kernel::proc_with_cref(block, target, handle));
    let thread = root(thread_obj(vm().c.thread));
    start_thread(th, thread, &argv, body, Some(handle))?;
    LIVE.fetch_add(1, Ordering::Relaxed);
    Ok(handle)
}
fn token(failed: bool) -> Value {
    intern(if failed { "aborted" } else { "exited" })
}
/// Publish only after the Ractor's main block and all of its siblings
/// have unwound. No Ruby method can publish a value early.
pub(super) fn complete(th: &mut Thread, t: Value, result: R) -> R {
    let _g = root_scope();
    let s = iv(t, "__ractor");
    let (failed, value) = match result {
        Ok(v) => (false, root(v)),
        Err(_) => {
            let err = root(th.clear_pending());
            if is_kill_token(err) {
                (false, Value::NIL)
            } else if is_exception(err) {
                (true, err)
            } else {
                (true, root(exc_new(vm().c.local_jump_error, "unexpected return")))
            }
        }
    };
    if failed && iv(t, "__report").truthy() && !is_a(value, vm().c.system_exit) {
        let message = format!("#<Thread:0x{:016x} run> terminated with exception (report_on_exception is true):\n{}", t.0, format_exception(th, value));
        let _ = crate::io::write_err(th, message.as_bytes());
        th.clear_pending();
    }
    // A child's ensure clause can start another thread. Re-scan after
    // joining the original set, keeping all handles rooted across yields.
    loop {
        let _round = root_scope();
        let threads = root(t_list(th, vm().c.thread, &[], Value::NIL)?);
        let children: Vec<_> = ary_ref(threads).iter().copied().filter(|&v| v != t).collect();
        if children.is_empty() {
            break;
        }
        for &child in &children {
            let _ = t_kill(th, child, &[], Value::NIL);
        }
        for child in children {
            if join_result(th, child, None).is_err() {
                th.clear_pending();
            }
        }
    }
    // A pending write can yield. Finish it before publishing the result
    // so the receiver cannot see a partially flushed returned stream.
    crate::io::flush_stdout(th);
    let state = actor(th, s)?;
    state.done = true;
    state.failed = failed;
    set_field(s, &mut state.result, value);
    // A scheduler's unblock hook may still run Ruby on this context
    // while notifying monitors. Leave a valid, empty local table.
    hash_clear(state.locals);
    let ports = std::mem::take(&mut state.monitors);
    root_all(&ports);
    LIVE.fetch_sub(1, Ordering::Relaxed);
    let pending = root(th.clear_pending());
    for p in ports {
        if send(th, p, token(failed), false).is_err() {
            // An abandoned monitor must not replace the Ractor's outcome.
            th.clear_pending();
        }
    }
    // A result may keep Thread.main alive beyond the lifetime of its
    // Ractor. Release native storage after the last possible callback.
    if !iv(t, "__ractor_native_storage").is_nil() {
        set(t, "__ractor_native_storage", Value::NIL);
    }
    // Monitor callbacks above still have access to their Ractor's IO.
    actor(th, s)?.stdio = [Value::NIL; 3];
    trace_ractor_end(id(s));
    th.head.pending = pending;
    Ok(Value::NIL)
}
pub(crate) fn ractor_before_fork(th: &mut Thread) -> R<()> {
    if current_ractor_id() != 1 {
        return Err(th.raise(ractor_error_class("IsolationError"), "can not fork from non-main Ractors"));
    }
    Ok(())
}
/// In the child the other Ractors have no running threads. Retire the
/// handles without executing inherited ensure blocks or monitor callbacks.
pub(crate) fn ractor_after_fork() {
    let all = iv(vm().c.thread, "__all");
    if !is_array(all) {
        return;
    }
    let survivor = current();
    for &t in ary_ref(all) {
        if t == survivor || t != iv(t, "__ractor_main") {
            continue;
        }
        let Some(state) = typed::<Actor>(iv(t, "__ractor")) else { continue };
        state.done = true;
        state.failed = false;
        state.result = Value::NIL;
        state.stdio = [Value::NIL; 3];
        state.monitors.clear();
        trace_ractor_end(state.id);
        hash_clear(state.locals);
        if let Some(port) = typed::<Port>(state.default_port) {
            port.closed = true;
            port.messages.clear();
        }
        if !iv(t, "__ractor_native_storage").is_nil() {
            set(t, "__ractor_native_storage", Value::NIL);
        }
    }
    ary(all).retain(|&t| t == survivor);
    LIVE.store(1, Ordering::Relaxed);
}
fn monitor(th: &mut Thread, s: Value, args: &[Value], _: Value) -> R {
    let p = args[0];
    port(th, p)?;
    let state = actor(th, s)?;
    if state.done {
        let status = token(state.failed);
        send(th, p, status, false)?;
        return Ok(Value::FALSE);
    }
    state.monitors.push(p);
    wb(s, p);
    Ok(Value::TRUE)
}
fn unmonitor(th: &mut Thread, s: Value, args: &[Value], _: Value) -> R {
    port(th, args[0])?;
    actor(th, s)?.monitors.retain(|&p| p != args[0]);
    Ok(s)
}
fn take(th: &mut Thread, s: Value, _: &[Value], _: Value) -> R {
    let caller = me();
    let state = actor(th, s)?;
    if !state.done {
        return Err(th.raise(ractor_error_class("Error"), "Ractor has not terminated"));
    }
    if !state.successor.is_nil() && state.successor != caller {
        return Err(th.raise(ractor_error_class("Error"), "Only the successor ractor can take a value"));
    }
    set_field(s, &mut state.successor, caller);
    Ok(ary_new(vec![bool_v(state.failed), state.result]))
}

fn local_get(th: &mut Thread, s: Value, args: &[Value], _: Value) -> R {
    if me() != s {
        return Err(th.runtime_error("Cannot get ractor local storage for non-current ractor"));
    }
    let key = tl_key(th, args[0])?;
    let table = actor(th, s)?.locals;
    Ok(hash_get(th, table, key)?.unwrap_or(Value::NIL))
}
fn local_set(th: &mut Thread, s: Value, args: &[Value], _: Value) -> R {
    if me() != s {
        return Err(th.runtime_error("Cannot set ractor local storage for non-current ractor"));
    }
    let key = tl_key(th, args[0])?;
    let table = actor(th, s)?.locals;
    hash_set(th, table, key, args[1])?;
    Ok(args[1])
}
fn store(th: &mut Thread, _: Value, args: &[Value], block: Value) -> R {
    let key = tl_key(th, args[0])?;
    let state = actor(th, me())?;
    let (table, lock) = (state.locals, state.lock);
    if let Some(v) = hash_get(th, table, key)? {
        return Ok(v);
    }
    mutex_lock(th, lock)?;
    let result = (|| {
        if let Some(v) = hash_get(th, table, key)? {
            return Ok(v);
        }
        let v = yield1(th, block, Value::NIL)?;
        hash_set(th, table, key, v)?;
        Ok(v)
    })();
    let _g = root_scope();
    let pending = root(th.clear_pending());
    mutex_unlock(th, lock)?;
    th.head.pending = pending;
    result
}

pub(super) fn setup(th: &mut Thread, _: Value, args: &[Value], _: Value) -> R {
    let (r, p) = (args[0], args[1]);
    if CLASSES.get().is_some() || !is_class(r) || !is_class(p)
        || const_get_own(vm().c.object, intern("Ractor")) != Some(r)
        || const_get_own(r, intern("Port")) != Some(p)
        || superclass_of(r) != vm().c.object || superclass_of(p) != vm().c.object
        || class_name(r) != "Ractor" || class_name(p) != "Ractor::Port"
    {
        return Err(th.type_error("invalid Ractor classes"));
    }
    let _g = root_scope();
    let main = root(new_actor(r, 1, Value::NIL, Value::NIL));
    vm().roots.extend([r, p, main]);
    let _ = CLASSES.set(Classes { actor: r, port: p, main });
    cdata(r).alloc = None;
    cdata(p).alloc = Some(alloc_port);
    def_s(r, "current", 0, |_, _, _, _| Ok(me()));
    def_s(r, "main", 0, |_, _, _, _| Ok(CLASSES.get().unwrap().main));
    def_s(r, "main?", 0, |_, _, _, _| Ok(bool_v(iv(current(), "__ractor").is_nil())));
    def_s(r, "count", 0, |_, _, _, _| Ok(usz(LIVE.load(Ordering::Relaxed))));
    def_s(r, "store_if_absent", 1, store);
    def(r, "[]", 1, local_get);
    def(r, "[]=", 2, local_set);
    def(r, "default_port", 0, default_port);
    def(r, "monitor", 1, monitor);
    def(r, "unmonitor", 1, unmonitor);
    def(r, "name", 0, |th, s, _, _| Ok(actor(th, s)?.name));
    def_private(r, "__result", 0, take);
    def_private(r, "__description", 0, |th, s, _, _| {
        let a = actor(th, s)?;
        Ok(ary_new(vec![usz(a.id), a.name, a.location, bool_v(a.done)]))
    });
    let sc = singleton_class_of(r).unwrap();
    def_private(sc, "__start", 4, start);
    def_private(sc, "__select_ports", 1, select);
    def_private(p, "__send_message", 2, |th, s, a, _| send(th, s, a[0], a[1].truthy()));
    def(p, "receive", 0, |th, s, _, _| Ok(receive(th, &[s], s)?.1));
    def(p, "closed?", 0, |_, s, _, _| Ok(bool_v(is_closed(s))));
    def(p, "close", 0, close);
    def(p, "inspect", 0, |th, s, _, _| {
        let state = port(th, s)?;
        let id = actor(th, state.owner)?.id;
        Ok(str_from(format!("#<Ractor::Port to:#{id} id:{}>", state.id)))
    });
    def_alias(p, "to_s", "inspect");
    for method in ["dup", "clone"] {
        def(p, method, if method == "dup" { 0 } else { -1 }, |th, s, _, _| {
            Err(th.type_error(format!("[bug] frozen object ({}) allocated", class_name(obj_class(s)))))
        });
    }
    Ok(main)
}
