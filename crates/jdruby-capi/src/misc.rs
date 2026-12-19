//! Threads/GVL, mutexes, IO, Time, Struct, Range, Marshal, Ractor
//! and other small parts of the API.
use crate::jmp::{catch, ok, raise};
use crate::*;
use jdruby_runtime::*;
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_long, c_void};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

// ---- threads / GVL --------------------------------------------------------------------
extern "C" {
    fn __errno_location() -> *mut c_int;
}

// SIGVTALRM is reserved by the VM (Signal.trap rejects it). Use it
// solely to break a blocking system call in a RUBY_UBF_IO worker.
// Leave dispositions inherited from an embedder or parent intact.
extern "C" fn io_interrupt(_: c_int) {}
static IO_INTERRUPT: std::sync::OnceLock<Option<libc::sighandler_t>> = std::sync::OnceLock::new();
fn trace_ubf() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var("JDRUBY_UBF_TRACE").as_deref() == Ok("1"))
}

pub(crate) fn init_io_interrupt() {
    VM_OWNER.set(true);
    IO_INTERRUPT.get_or_init(|| unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        let check = libc::sigaction(libc::SIGVTALRM, std::ptr::null(), &mut old);
        if trace_ubf() {
            eprintln!("jdruby ubf: SIGVTALRM inherited query={check} default={}", old.sa_sigaction == libc::SIG_DFL);
        }
        if check != 0 || old.sa_sigaction != libc::SIG_DFL {
            return None;
        }
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = io_interrupt as *const () as libc::sighandler_t;
        // Do not restart the blocked syscall after the handler returns.
        libc::sigemptyset(&mut action.sa_mask);
        let rc = libc::sigaction(libc::SIGVTALRM, &action, std::ptr::null_mut());
        if trace_ubf() {
            eprintln!("jdruby ubf: SIGVTALRM install={rc}");
        }
        (rc == 0).then_some(action.sa_sigaction)
    });
}

fn owns_io_interrupt() -> bool {
    let Some(&Some(handler)) = IO_INTERRUPT.get() else {
        return false;
    };
    // A native extension may have since claimed the signal.
    unsafe {
        let mut current: libc::sigaction = std::mem::zeroed();
        let check = libc::sigaction(libc::SIGVTALRM, std::ptr::null(), &mut current);
        let ok = check == 0 && current.sa_sigaction == handler;
        if !ok && trace_ubf() {
            eprintln!("jdruby ubf: SIGVTALRM unavailable, query={check}");
        }
        ok
    }
}

// A native worker may only re-enter Ruby on its originating green thread.
// Neither VM pointers nor the GC's per-thread state are safe on this worker.
// The socket is only a wakeup descriptor. Callback addresses and arguments
// never come from bytes read from a descriptor accessible to user code.
type NativeFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
enum NativeEvent {
    Call(NativeFn, usize, c_int),
    Done,
}
struct NativeWorker {
    wake: UnixStream,
    send: mpsc::Sender<NativeEvent>,
    reply: mpsc::Receiver<(usize, c_int)>,
    interrupted: Arc<AtomicBool>,
    thread: u64,
}
thread_local! {
    static VM_OWNER: Cell<bool> = const { Cell::new(false) };
    static WORKER: RefCell<Option<NativeWorker>> = const { RefCell::new(None) };
}
impl NativeWorker {
    fn notify(&self, event: NativeEvent) {
        if self.send.send(event).is_ok() {
            let _ = std::io::Write::write_all(&mut &self.wake, &[1]);
        }
    }
}
struct NativeWait {
    wake: UnixStream,
    events: mpsc::Receiver<NativeEvent>,
    reply: mpsc::Sender<(usize, c_int)>,
}
impl NativeWait {
    /// Process at most one callback. The native caller keeps its arguments
    /// live until it receives our reply, including across Ruby thread switches.
    fn poll(&self, t: &mut Thread, deadline: Option<Instant>, interruptible: bool) -> R<Option<bool>> {
        let fd = self.wake.as_raw_fd();
        let ready = sched_wait_native(t, fd, deadline, interruptible)?;
        if ready != Some(true) {
            return Ok(ready);
        }
        // Avoid blocking the VM if another consumer drained the socket.
        let mut byte = 0u8;
        unsafe { libc::recv(fd, (&mut byte as *mut u8).cast(), 1, libc::MSG_DONTWAIT) };
        match self.events.try_recv() {
            Ok(NativeEvent::Done) | Err(mpsc::TryRecvError::Disconnected) => Ok(Some(true)),
            Err(mpsc::TryRecvError::Empty) => Ok(Some(false)),
            Ok(NativeEvent::Call(f, data, errno)) => {
                // A non-local exit must release the worker before unwinding
                // through its C caller. In particular, never longjmp across
                // the owner of the join handle or either end of a channel.
                let result = catch(|| unsafe {
                    *__errno_location() = errno;
                    Value(f(data as *mut c_void) as u64)
                });
                let errno = unsafe { *__errno_location() };
                let bits = result.as_ref().map_or(0, |v| v.0);
                if jdruby_gc::is_heap_object(bits) {
                    root(Value(bits));
                }
                let _ = self.reply.send((bits as usize, errno));
                result?;
                Ok(Some(false))
            }
        }
    }
}

/// Runs a GVL-free function. Ruby threads are green threads on one OS thread, so a
/// blocking call made in place (nio4r's patched libev wraps epoll_wait in this; puma's
/// reactor) would freeze every other Ruby thread. The function therefore runs on a
/// helper OS thread (it must not touch Ruby objects - that is the API contract) while
/// the calling Ruby thread waits in the scheduler on a socketpair the helper signals.
/// An interrupt (Thread#raise/kill) requests unblocking, waits for the call to
/// finish, then raises. errno is carried back.
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_without_gvl(f: *const c_void, d1: *mut c_void, ubf: *const c_void, d2: *mut c_void) -> *mut c_void {
    rb_nogvl(f, d1, ubf, d2, 0)
}

unsafe fn without_gvl(f: NativeFn, d1: *mut c_void, ubf: *const c_void, d2: *mut c_void, defer: bool) -> R<(*mut c_void, c_int)> {
    use std::os::unix::thread::JoinHandleExt;
    let errno = *__errno_location();
    let t = th();
    if defer {
        if sched_native_interrupted(sched_current()) {
            return Ok((std::ptr::null_mut(), 0));
        }
    } else {
        sched_check_interrupt(t, true)?;
    }
    let _roots = root_scope();
    let (rd, wr) = UnixStream::pair()
        .map_err(|e| t.raise(vm().c.thread_error, format!("cannot create completion socket: {e}")))?;
    let (send, events) = mpsc::channel();
    let (reply, responses) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    let thread = sched_locals(sched_current()).0;
    let worker = NativeWorker { wake: wr, send, reply: responses, interrupted: interrupted.clone(), thread };
    let wait = NativeWait { wake: rd, events, reply };
    let io = ubf as isize == -1 && owns_io_interrupt();
    let da = d1 as usize;
    let h = std::thread::Builder::new().spawn(move || {
        if io {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGVTALRM);
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
        }
        WORKER.set(Some(worker));
        unsafe { *__errno_location() = errno };
        let r = unsafe { f(da as *mut c_void) } as usize;
        let e = unsafe { *__errno_location() };
        if let Some(worker) = WORKER.take() {
            worker.notify(NativeEvent::Done);
        }
        (r, e)
    }).map_err(|e| t.raise(vm().c.thread_error, format!("cannot create native thread: {e}")))?;
    let fd = wait.wake.as_raw_fd();
    let mut pending = None;
    let mut stopping = false;
    let mut attempts = 0u64;
    loop {
        // The worker can still be using data on the suspended C stack, or
        // waiting to re-enter the VM. Always serve callbacks until it exits.
        // Retry I/O wakeups if a signal raced with syscall entry.
        let retry = stopping && io && owns_io_interrupt();
        if retry {
            let rc = libc::pthread_kill(h.as_pthread_t() as libc::pthread_t, libc::SIGVTALRM);
            attempts += 1;
            if trace_ubf() && attempts.is_power_of_two() {
                eprintln!("jdruby ubf: fd={fd} pthread_kill={rc} attempt={attempts}");
            }
        }
        let deadline = retry.then(|| Instant::now() + Duration::from_millis(10));
        match wait.poll(t, deadline, !stopping) {
            Ok(Some(true)) => break,
            Ok(Some(false)) => continue,
            Ok(None) => {}
            Err(_) => {
                let p = root(t.clear_pending());
                pending.get_or_insert(p);
            }
        }
        if stopping {
            continue;
        }
        stopping = true;
        interrupted.store(true, Ordering::Release);
        if trace_ubf() {
            eprintln!("jdruby ubf: interrupted fd={fd} native_io={io}");
        }
        if !ubf.is_null() && ubf as isize != -1 {
            let u: unsafe extern "C" fn(*mut c_void) = std::mem::transmute(ubf);
            if catch(|| { u(d2); Value::NIL }).is_err() {
                pending.get_or_insert(root(t.clear_pending()));
            }
        }
    }
    let (result, errno) = h.join().map_err(|_| t.raise(vm().c.thread_error, "native callback failed"))?;
    if stopping && trace_ubf() {
        eprintln!("jdruby ubf: native worker done fd={fd} attempts={attempts}");
    }
    if let Some(value) = pending {
        t.head.pending = value;
        return Err(Exc);
    }
    if !defer {
        sched_check_interrupt(t, true)?;
    }
    Ok((result as *mut c_void, errno))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_without_gvl2(f: *const c_void, d1: *mut c_void, u: *const c_void, d2: *mut c_void) -> *mut c_void {
    rb_nogvl(f, d1, u, d2, 1 /* RB_NOGVL_INTR_FAIL */)
}
#[no_mangle]
pub unsafe extern "C" fn rb_nogvl(f: *const c_void, d1: *mut c_void, u: *const c_void, d2: *mut c_void, fl: c_int) -> *mut c_void {
    if !VM_OWNER.get() || f.is_null() {
        *__errno_location() = libc::EINVAL;
        return std::ptr::null_mut();
    }
    // Drop sockets, channels, join handles and GC roots before non-local
    // exit to the C caller's catch frame.
    let (result, errno) = ok(without_gvl(std::mem::transmute(f), d1, u, d2, fl & 1 != 0));
    *__errno_location() = errno;
    result
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_with_gvl(f: *const c_void, d: *mut c_void) -> *mut c_void {
    if f.is_null() {
        *__errno_location() = libc::EINVAL;
        return std::ptr::null_mut();
    }
    let callback: NativeFn = std::mem::transmute(f);
    if VM_OWNER.get() {
        // Ruby 4 allows direct use while already holding the GVL.
        return callback(d);
    }
    let errno = *__errno_location();
    let response = WORKER.with_borrow(|slot| {
        let worker = slot.as_ref()?;
        worker.notify(NativeEvent::Call(callback, d as usize, errno));
        worker.reply.recv().ok()
    });
    let (result, errno) = response.unwrap_or((0, libc::EPERM));
    *__errno_location() = errno;
    result as *mut c_void
}
#[no_mangle]
pub unsafe extern "C" fn ruby_thread_has_gvl_p() -> c_int {
    c_int::from(VM_OWNER.get())
}
#[no_mangle]
pub unsafe extern "C" fn ruby_native_thread_p() -> c_int {
    c_int::from(VM_OWNER.get() || WORKER.with_borrow(Option::is_some))
}
/// Nonzero when the native stack is near its limit (gc.c ruby_stack_check; json 3.3
/// checks it before recursing). compat5
#[no_mangle]
pub unsafe extern "C" fn ruby_stack_check() -> c_int {
    let here = 0u8;
    let sp = &here as *const u8 as usize;
    let lim = th().stack_limit;
    (lim != 0 && sp < lim + 64 * 1024) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_current() -> Value {
    *sched_locals(sched_current())
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_main() -> Value {
    let local = ivar_get(rb_thread_current(), intern("__ractor_main"));
    if local.is_nil() { *sched_locals(Value::NIL) } else { local }
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_local_aref(t: Value, id: ID) -> Value {
    ok(call(th(), t, intern("[]"), &[id2sym(id)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_local_aset(t: Value, id: ID, v: Value) -> Value {
    ok(call(th(), t, intern("[]="), &[id2sym(id), v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_schedule() {
    ok(sched_pass(th()));
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_check_ints() {
    ok(sched_check_interrupt(th(), true));
    ok(sched_tick(th()));
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_interrupted(t: Value) -> c_int {
    if VM_OWNER.get() {
        return c_int::from(is_a(t, vm().c.thread) && sched_native_interrupted(ivar_get(t, intern("__ctx"))));
    }
    // The caller is allowed to check this inside a blocking region. Do
    // not dereference Ruby values or scheduler state on a worker.
    c_int::from(WORKER.with_borrow(|slot| {
        slot.as_ref().is_some_and(|w| w.thread == t.0 && w.interrupted.load(Ordering::Acquire))
    }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_alone() -> c_int {
    let me = rb_thread_current();
    if me != rb_thread_main() {
        return 0;
    }
    let all = ivar_get(vm().c.thread, intern("__all"));
    let key = intern("__ractor");
    let ractor = ivar_get(me, key);
    let ctx = intern("__ctx");
    c_int::from(!is_array(all) || !ary_ref(all).iter().any(|&other| {
        other != me && ivar_get(other, key) == ractor && sched_alive(ivar_get(other, ctx))
    }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wait_fd(fd: c_int) -> c_int {
    rb_wait_for_single_fd(fd, 1, std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_fd_writable(fd: c_int) -> c_int {
    rb_wait_for_single_fd(fd, 4, std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_sleep(sec: c_int) {
    ok(call(th(), vm().c.kernel, intern("sleep"), &[Value::fixnum(sec as i64)]));
}
#[repr(C)]
pub struct Timeval {
    sec: i64,
    usec: i64,
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wait_for(tv: Timeval) {
    let seconds = tv.sec as f64 + tv.usec as f64 * 0.000001;
    let duration = Duration::try_from_secs_f64(seconds).ok();
    if duration.and_then(|d| Instant::now().checked_add(d)).is_none() {
        raise(vm().c.argument_error, "invalid time interval");
    }
    ok(call(th(), vm().c.kernel, intern("sleep"), &[float_new(seconds)]));
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_run(t: Value) -> Value {
    ok(call(th(), t, intern("run"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wakeup(t: Value) -> Value {
    ok(call(th(), t, intern("wakeup"), &[]))
}

// Keep the entry point private. The callback's argument can be an opaque
// pointer or a Ruby VALUE, in which case it must survive until the child runs.
struct ThreadEntry {
    function: Option<unsafe extern "C" fn(*mut c_void) -> Value>,
    arg: *mut c_void,
    object: Value,
}
impl Payload for ThreadEntry {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.object);
    }
}
fn native_entry(t: &mut Thread, p: Value, _: &[Value], _: Value) -> R {
    let data = rproc(p).extra;
    let Some(entry) = typed::<ThreadEntry>(data) else {
        return Err(t.raise(vm().c.thread_error, "invalid native thread"));
    };
    let Some(function) = entry.function.take() else {
        return Err(t.raise(vm().c.thread_error, "native thread already started"));
    };
    let arg = if entry.object.is_nil() { entry.arg } else { entry.object.0 as *mut c_void };
    catch(|| unsafe { function(arg) })
}
unsafe fn native_thread(f: *const c_void, arg: *mut c_void) -> R {
    let _roots = root_scope();
    let Some(start) = START_NATIVE_THREAD.get().filter(|_| !f.is_null()) else {
        return Err(th().raise(vm().c.thread_error, "invalid native thread"));
    };
    let object = if jdruby_gc::is_heap_object(arg as u64) { root(Value(arg as u64)) } else { Value::NIL };
    let entry = ThreadEntry { function: Some(std::mem::transmute(f)), arg, object };
    let data = root(typed_new(vm().c.object, Kind::Data, Box::new(entry)));
    let block = root(native_proc(native_entry, data, 0, false));
    start(th(), block)
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_create(f: *const c_void, arg: *mut c_void) -> Value {
    ok(native_thread(f, arg))
}
fn mutex_class() -> Value {
    path_lookup("Thread::Mutex").or_else(|| path_lookup("Mutex")).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_new() -> Value {
    ok(call(th(), mutex_class(), intern("new"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_lock(m: Value) -> Value {
    ok(call(th(), m, intern("lock"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_unlock(m: Value) -> Value {
    ok(call(th(), m, intern("unlock"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_trylock(m: Value) -> Value {
    ok(call(th(), m, intern("try_lock"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_locked_p(m: Value) -> Value {
    ok(call(th(), m, intern("locked?"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_sleep(m: Value, t: Value) -> Value {
    ok(call(th(), m, intern("sleep"), &[t]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mutex_synchronize(m: Value, f: *const c_void, arg: Value) -> Value {
    rb_mutex_lock(m);
    unsafe extern "C" fn unlock(m: Value) -> Value {
        rb_mutex_unlock(m)
    }
    crate::method::rb_ensure(f, arg, unlock as *const c_void, m)
}

// ---- Ractor (local storage is in data.rs alongside GC callbacks) ------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_ext_ractor_safe(_f: bool) {}
#[no_mangle]
pub unsafe extern "C" fn rb_ext_resolve_symbol(_f: *const c_char, _s: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_main_p_() -> bool {
    ivar_get(rb_thread_current(), intern("__ractor")).is_nil()
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_shareable_p(v: Value) -> bool {
    RACTOR_SHAREABLE.get().map_or(!v.is_heap(), |check| check(v))
}
fn ractor_make_shareable(v: Value, copy: bool) -> Value {
    let Some(make) = MAKE_RACTOR_SHAREABLE.get() else {
        raise(vm().c.runtime_error, "Ractor is not initialized")
    };
    ok(make(th(), v, copy))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_make_shareable(v: Value) -> Value {
    ractor_make_shareable(v, false)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_make_shareable_copy(v: Value) -> Value {
    ractor_make_shareable(v, true)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stdin() -> Value {
    gvar_raw("$stdin")
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stdout() -> Value {
    gvar_raw("$stdout")
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stderr() -> Value {
    gvar_raw("$stderr")
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stdin_set(io: Value) {
    set_standard_stream(0, io);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stdout_set(io: Value) {
    set_standard_stream(1, io);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_stderr_set(io: Value) {
    set_standard_stream(2, io);
}

// ---- IO ---------------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_io_write(io: Value, s: Value) -> Value {
    ok(call(th(), io, intern("write"), &[s]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_puts(argc: c_int, argv: *const Value, io: Value) -> Value {
    ok(call(th(), io, intern("puts"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_print(argc: c_int, argv: *const Value, io: Value) -> Value {
    ok(call(th(), io, intern("print"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_flush(io: Value) -> Value {
    ok(call(th(), io, intern("flush"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_close(io: Value) -> Value {
    ok(call(th(), io, intern("close"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_gets(io: Value) -> Value {
    ok(call(th(), io, intern("gets"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_getbyte(io: Value) -> Value {
    ok(call(th(), io, intern("getbyte"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_ungetc(io: Value, c: Value) -> Value {
    ok(call(th(), io, intern("ungetc"), &[c]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_ungetbyte(io: Value, c: Value) -> Value {
    ok(call(th(), io, intern("ungetbyte"), &[c]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_binmode(io: Value) -> Value {
    ok(call(th(), io, intern("binmode"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_addstr(io: Value, s: Value) -> Value {
    ok(call(th(), io, intern("<<"), &[s]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_printf(argc: c_int, argv: *const Value, io: Value) -> Value {
    ok(call(th(), io, intern("printf"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_get_io(io: Value) -> Value {
    let result = rb_io_check_io(io);
    if result.is_nil() { raise(vm().c.type_error, "expected IO"); }
    result
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_io(io: Value) -> Value {
    if crate::object::type_of(io) == crate::object::T_FILE { return io; }
    let result = ok(call_opt(th(), io, intern("to_io"), &[])).unwrap_or(Value::NIL);
    if !result.is_nil() { crate::object::rb_check_type(result, crate::object::T_FILE); }
    result
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_taint_check(io: Value) -> Value {
    ok(check_frozen(th(), io));
    io
}

fn native_fd(io: Value) -> Option<c_int> {
    let state = vm().hooks.io_descriptor?(io)?;
    if !state.initialized { raise(vm().c.io_error, "uninitialized stream"); }
    Some(state.fd)
}

/// The OpenSSL gem uses this even after the IO has been closed. Neither
/// the FD lookup nor the status query may dispatch an overridden method.
#[no_mangle]
pub unsafe extern "C" fn rb_io_closed_p(io: Value) -> Value {
    let Some(fd) = native_fd(io) else { raise(vm().c.type_error, "expected IO") };
    Value::from_bool(fd < 0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_descriptor(io: Value) -> c_int {
    if let Some(fd) = native_fd(io) {
        if fd < 0 { raise(vm().c.io_error, "closed stream"); }
        return fd;
    }
    if let Some(v) = ok(call_opt(th(), io, intern("fileno"), &[])) {
        return crate::num::rb_num2int(v) as c_int;
    }
    let _ = th().type_error(format!("expected IO or #fileno, {} given", class_name(obj_class(io))));
    crate::jmp::throw()
}
/// rb_array_len: an inline function in CRuby's rarray.h, referenced as a symbol by
/// extensions built without inlining (rbs).
#[no_mangle]
pub unsafe extern "C" fn rb_array_len(a: Value) -> c_long {
    ok(call(th(), a, intern("length"), &[])).as_fixnum() as c_long
}
/// ruby/internal/memory.h's overflow error for xmalloc2-style size products (erb's escape.so).
#[no_mangle]
pub unsafe extern "C" fn ruby_malloc_size_overflow(x: usize, y: usize) -> ! {
    raise(vm().c.argument_error, &format!("integer overflow: {} * {} > {}", x, y, usize::MAX))
}
static mut VM_AT_EXIT: Vec<unsafe extern "C" fn(*mut c_void)> = Vec::new();
extern "C" fn run_vm_at_exit() {
    let l = unsafe { std::mem::take(&mut *(&raw mut VM_AT_EXIT)) };
    for f in l.into_iter().rev() {
        unsafe { f(std::ptr::null_mut()) };
    }
}
extern "C" {
    fn atexit(f: extern "C" fn()) -> c_int;
}
/// ruby/vm.h: hooks run at process exit (last registered first); the VM handle
/// passed is NULL (jdruby has one VM and no handle object).
#[no_mangle]
pub unsafe extern "C" fn ruby_vm_at_exit(f: unsafe extern "C" fn(*mut c_void)) {
    let l = &mut *(&raw mut VM_AT_EXIT);
    if l.is_empty() {
        atexit(run_vm_at_exit);
    }
    l.push(f);
}
#[no_mangle]
pub unsafe extern "C" fn ruby_vm_destruct(_vm: *mut c_void) -> c_int {
    run_vm_at_exit();
    0
}
/// RFILE is a borrowed view, valid while the IO remains reachable. A
/// closed IO has a negative fd. An uninitialized IO has a null fptr.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rfile(io: Value) -> *mut RbFile {
    let Some(get) = vm().hooks.io_rfile else { raise(vm().c.type_error, "expected IO") };
    ok(get(th(), io))
}
/// Keep the symbol for extensions built against earlier JDRuby headers.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_io_fptr(io: Value) -> *mut RbIoT {
    let f = (*rb_jd_rfile(rb_io_taint_check(io))).fptr;
    rb_io_check_closed(f);
    f
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_initialized(f: *mut RbIoT) {
    if f.is_null() { raise(vm().c.io_error, "uninitialized stream"); }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_closed(f: *mut RbIoT) {
    rb_io_check_initialized(f);
    // An alias may have closed this descriptor since the last RFILE
    // lookup. Check the owner before acting on a cached descriptor.
    let current = (*rb_jd_rfile((*f).self_)).fptr;
    if current != f || (*current).fd < 0 { raise(vm().c.io_error, "closed stream"); }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_readable(f: *mut RbIoT) {
    rb_io_check_closed(f);
    if (*f).mode & 1 == 0 { raise(vm().c.io_error, "not opened for reading"); }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_writable(f: *mut RbIoT) {
    rb_io_check_closed(f);
    if (*f).mode & 2 == 0 { raise(vm().c.io_error, "not opened for writing"); }
}
/// io.c rb_io_set_nonblock: O_NONBLOCK on the descriptor (was a no-op macro: nio4r
/// ByteBuffer#read_from then blocked the whole VM in read(2)). compat5
#[no_mangle]
pub unsafe extern "C" fn rb_io_set_nonblock(f: *mut RbIoT) {
    rb_io_check_closed(f);
    let fd = (*f).fd;
    let fl = fcntl(fd, libc::F_GETFL);
    if fl >= 0 && fl & libc::O_NONBLOCK == 0 {
        fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
    }
}
/// rb_io_wait(io, events, timeout): waits through IO#wait(events, timeout), so the other
/// green threads run meanwhile (it returned "ready" at once: pg's wait_for_notify spun in
/// C forever and starved the thread that sends the NOTIFY). Ready events, false on timeout.
#[no_mangle]
pub unsafe extern "C" fn rb_io_wait(io: Value, ev: Value, t: Value) -> Value {
    let r = ok(call(th(), io, intern("wait"), &[ev, t]));
    if r.is_nil() { Value::FALSE } else { r }
}
/// rb_io_maybe_wait_*: after a failed non-blocking call, wait for the IO when errno says
/// "try again" (EAGAIN/EWOULDBLOCK, EINTR); 1 = retry, 0 = give up (timeout / real error).
unsafe fn maybe_wait(e: c_int, io: Value, ev: i64, t: Value) -> c_int {
    match e {
        4 => 1, // EINTR
        11 => i32::from(rb_io_wait(io, Value::fixnum(ev), t).truthy()),
        _ => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_maybe_wait_readable(e: c_int, io: Value, t: Value) -> c_int {
    maybe_wait(e, io, 1, t)
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_maybe_wait_writable(e: c_int, io: Value, t: Value) -> c_int {
    maybe_wait(e, io, 4, t)
}
/// rb_wait_for_single_fd(fd, RB_WAITFD_IN/PRI/OUT (1/2/4 = poll bits), struct timeval *):
/// Ready events, 0 on timeout, -1 on failure. Exceptions propagate to the
/// C caller's tag as they would for any other blocking Ruby API.
#[no_mangle]
pub unsafe extern "C" fn rb_wait_for_single_fd(fd: c_int, ev: c_int, tv: *mut c_void) -> c_int {
    if fd < 0 && tv.is_null() {
        *__errno_location() = libc::EBADF;
        return -1;
    }
    let dl = if tv.is_null() {
        None
    } else {
        let p = tv as *const i64;
        let d = std::time::Duration::from_secs((*p).max(0) as u64) + std::time::Duration::from_micros((*p.add(1)).max(0) as u64);
        Instant::now().checked_add(d)
    };
    let rev = ok(sched_wait_fd(th(), fd, ev as i16, dl));
    if rev & libc::POLLNVAL != 0 {
        *__errno_location() = libc::EBADF;
        return -1;
    }
    let mut ready = 0;
    if rev & (libc::POLLIN | libc::POLLRDNORM | libc::POLLRDBAND | libc::POLLHUP | libc::POLLERR) != 0 {
        ready |= 1;
    }
    if rev & (libc::POLLOUT | libc::POLLWRNORM | libc::POLLWRBAND | libc::POLLERR) != 0 {
        ready |= 4;
    }
    if rev & libc::POLLPRI != 0 {
        ready |= 2;
    }
    if rev & libc::POLLERR != 0 { ready | ev } else { ready }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_extract_encoding_option(_o: Value, _e: *mut c_void, _e2: *mut c_void, _f: *mut c_int) -> c_int {
    0
}
extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn dup(fd: c_int) -> c_int;
}
const O_CLOEXEC: c_int = 0o2000000;
#[no_mangle]
pub unsafe extern "C" fn rb_cloexec_open(path: *const c_char, flags: c_int, mode: c_int) -> c_int {
    open(path, flags | O_CLOEXEC, mode)
}
#[no_mangle]
pub unsafe extern "C" fn rb_cloexec_dup(fd: c_int) -> c_int {
    let r = dup(fd);
    if r >= 0 {
        rb_fd_fix_cloexec(r);
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn rb_cloexec_pipe(fds: *mut c_int) -> c_int {
    let r = pipe(fds);
    if r == 0 {
        rb_fd_fix_cloexec(*fds);
        rb_fd_fix_cloexec(*fds.add(1));
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn rb_fd_fix_cloexec(fd: c_int) {
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    if fd > 2 {
        fcntl(fd, F_SETFD, FD_CLOEXEC);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_update_max_fd(_fd: c_int) {}
#[no_mangle]
pub unsafe extern "C" fn rb_reserved_fd_p(_fd: c_int) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_p(v: Value) {
    ok(call(th(), vm().c.kernel, intern("p"), &[v]));
}
#[no_mangle]
pub unsafe extern "C" fn rb_write_error2(p: *const c_char, n: c_long) {
    write_stderr(mem(p, n as i64));
}
#[no_mangle]
pub unsafe extern "C" fn rb_write_error(p: *const c_char) {
    write_stderr(cbytes(p));
}
#[no_mangle]
pub unsafe extern "C" fn rb_lastline_get() -> Value {
    gvar_raw("$_")
}
#[no_mangle]
pub unsafe extern "C" fn rb_lastline_set(v: Value) {
    let _ = gvar_set(th(), intern("$_"), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_backref_get() -> Value {
    ok(gvar_get(th(), intern("$~")))
}
#[no_mangle]
pub unsafe extern "C" fn rb_backref_set(v: Value) {
    let _ = gvar_set(th(), intern("$~"), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_get_argv() -> Value {
    gvar_raw("$*")
}

// ---- Time ---------------------------------------------------------------------------------
#[repr(C)]
pub struct Timespec {
    pub sec: i64,
    pub nsec: c_long,
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_new(sec: i64, usec: c_long) -> Value {
    rb_time_nano_new(sec, usec * 1000)
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_nano_new(sec: i64, nsec: c_long) -> Value {
    // Time.at(Rational): exact and supported by every Time.at implementation
    let total = int_from_i128(sec as i128 * 1_000_000_000 + nsec as i128);
    let r = crate::num::rb_rational_new(total, Value::fixnum(1_000_000_000));
    ok(call(th(), vm().c.time, intern("at"), &[r]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_timespec_new(ts: *const Timespec, offset: c_int) -> Value {
    let t = rb_time_nano_new((*ts).sec, (*ts).nsec);
    if offset == i32::MAX - 1 {
        ok(call(th(), t, intern("utc"), &[]))
    } else if offset == i32::MAX {
        t
    } else {
        ok(call(th(), t, intern("localtime"), &[Value::fixnum(offset as i64)]))
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_num_new(v: Value, off: Value) -> Value {
    let t = ok(call(th(), vm().c.time, intern("at"), &[v]));
    if off.is_nil() { t } else { ok(call(th(), t, intern("localtime"), &[off])) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_timespec(t: Value) -> Timespec {
    let (s, n) = if is_integer(t) || is_float(t) {
        let f = float_val(ok(call(th(), t, intern("to_f"), &[])));
        (f.floor() as i64, ((f - f.floor()) * 1e9) as c_long)
    } else {
        let s = ok(call(th(), t, intern("to_i"), &[]));
        let n = ok(call(th(), t, intern("nsec"), &[]));
        (int_to_i64(s).unwrap_or(0), n.as_fixnum() as c_long)
    };
    Timespec { sec: s, nsec: n }
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_timeval(t: Value) -> Timeval {
    let ts = rb_time_timespec(t);
    Timeval { sec: ts.sec, usec: (ts.nsec / 1000) as i64 }
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_interval(t: Value) -> Timeval {
    if (is_integer(t) || is_float(t)) && float_val(ok(call(th(), t, intern("to_f"), &[]))) < 0.0 {
        raise(vm().c.argument_error, "time interval must not be negative");
    }
    rb_time_timeval(t)
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_timespec_interval(t: Value) -> Timespec {
    rb_time_timespec(t)
}
#[no_mangle]
pub unsafe extern "C" fn rb_time_utc_offset(t: Value) -> Value {
    ok(call(th(), t, intern("utc_offset"), &[]))
}

// ---- Struct ---------------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_jd_struct_define(name: *const c_char, members: Value, under: Value) -> Value {
    let mut a: Vec<Value> = vec![];
    let named = !name.is_null() && under.is_nil();
    if named {
        a.push(str_new(cbytes(name)));
    }
    a.extend(ary_ref(members).iter().copied());
    let s = ok(call(th(), vm().c.struct_, intern("new"), &a));
    if !name.is_null() && !under.is_nil() {
        const_set(under, intern(cstr(name)), s);
    }
    s
}
/// rb_data_define(super, "a", "b", NULL) (include/ruby/jd_inline.h): `super.define(:a, :b)`,
/// super nil/0 = Data.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_data_define(sup: Value, members: Value) -> Value {
    let base = if sup.is_nil() || sup.bits() == 0 {
        match const_get_own(vm().c.object, intern("Data")) {
            Some(d) => d,
            None => return Value::NIL,
        }
    } else {
        sup
    };
    let a: Vec<Value> = ary_ref(members).iter().copied().collect();
    ok(call(th(), base, intern("define"), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_new_from(klass: Value, argc: c_int, argv: *const Value) -> Value {
    ok(call(th(), klass, intern("new"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_alloc(klass: Value, values: Value) -> Value {
    let a = ary_ref(values).clone();
    ok(call(th(), klass, intern("new"), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_aref(s: Value, i: Value) -> Value {
    // a Range is a 3-member struct in CRuby (begin, end, excl): oj dumps it this way. compat5
    if is_range(s) && i.is_fixnum() {
        let r = rrange(s);
        return match i.as_fixnum() {
            0 => r.beg,
            1 => r.end,
            2 => if r.excl { Value::TRUE } else { Value::FALSE },
            _ => Value::NIL,
        };
    }
    if is_data_obj(s) && i.is_fixnum() {
        // Data instances are T_STRUCT in CRuby too, but have no #[]: read the member
        let m = rb_struct_members(s);
        let k = i.as_fixnum();
        let n = ary_ref(m).len() as i64;
        let k = if k < 0 { k + n } else { k };
        return match ary_ref(m).get(k.max(0) as usize).copied() {
            Some(name) if k >= 0 => ok(call(th(), s, intern("public_send"), &[name])),
            _ => Value::NIL,
        };
    }
    ok(call(th(), s, intern("[]"), &[i]))
}
/// An instance of a Data class (no Struct#[]: the C struct API reads its members).
unsafe fn is_data_obj(s: Value) -> bool {
    match path_lookup("Data") {
        Some(d) => is_a(s, d),
        None => false,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_aset(s: Value, i: Value, v: Value) -> Value {
    // RSTRUCT_SET on a Data instance (no #[]=): write the member slot (oj Data load). compat6
    if i.is_fixnum() && is_data_obj(s) {
        // CRuby rb_struct_aset -> rb_struct_modify: a frozen (initialized) Data raises
        crate::object::rb_check_frozen(s);
        let n = ary_ref(rb_struct_members(s)).len() as i64;
        let k = i.as_fixnum();
        let k = if k < 0 { k + n } else { k };
        if let Some(h) = jdruby_runtime::obj::STRUCT_SET_HOOK {
            if k >= 0 && h(s, k as usize, v) {
                return v;
            }
        }
    }
    ok(call(th(), s, intern("[]="), &[i, v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_getmember(s: Value, id: ID) -> Value {
    if is_range(s) || is_data_obj(s) {
        let m = rb_struct_members(s);
        if let Some(k) = ary_ref(m).iter().position(|&x| x == id2sym(id)) {
            return rb_struct_aref(s, Value::fixnum(k as i64));
        }
    }
    ok(call(th(), s, intern("[]"), &[id2sym(id)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_members(s: Value) -> Value {
    if is_range(s) {
        return ary_new(vec![intern("begin"), intern("end"), intern("excl")]);
    }
    ok(call(th(), s, intern("members"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_s_members(c: Value) -> Value {
    if is_class_or_module(c) && ok(call(th(), c, intern("<="), &[vm().c.range])).truthy() {
        return ary_new(vec![intern("begin"), intern("end"), intern("excl")]);
    }
    ok(call(th(), c, intern("members"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_struct_size(s: Value) -> Value {
    // RSTRUCT_LEN of a Range is 3 (begin, end, excl), of a Data its member count. compat5
    if is_range(s) {
        return Value::fixnum(3);
    }
    if is_data_obj(s) {
        return Value::fixnum(ary_ref(rb_struct_members(s)).len() as i64);
    }
    ok(call(th(), s, intern("size"), &[]))
}

// ---- Range ------------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_range_new(b: Value, e: Value, excl: c_int) -> Value {
    range_new(b, e, excl != 0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_range_values(r: Value, b: *mut Value, e: *mut Value, excl: *mut c_int) -> c_int {
    if is_range(r) {
        let x = rrange(r);
        *b = x.beg;
        *e = x.end;
        *excl = x.excl as c_int;
        return 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_range_beg_len(r: Value, begp: *mut c_long, lenp: *mut c_long, len: c_long, err: c_int) -> Value {
    let (mut b, mut e, mut x) = (Value::NIL, Value::NIL, 0);
    if rb_range_values(r, &mut b, &mut e, &mut x) == 0 {
        return Value::FALSE;
    }
    let mut beg = if b.is_nil() { 0 } else { ok(expect_int(th(), b)) as c_long };
    let mut end = if e.is_nil() { len } else { ok(expect_int(th(), e)) as c_long };
    let orig = (beg, end);
    if beg < 0 {
        beg += len;
        if beg < 0 {
            return out_of_range(r, orig, err);
        }
    }
    if end < 0 {
        end += len;
    }
    if !e.is_nil() && x == 0 {
        end += 1;
    }
    if err == 0 || err == 2 {
        if beg > len {
            return out_of_range(r, orig, err);
        }
        if end > len {
            end = len;
        }
    }
    *begp = beg;
    *lenp = (end - beg).max(0);
    Value::TRUE
}
fn out_of_range(r: Value, _o: (c_long, c_long), err: c_int) -> Value {
    if err != 0 {
        let d = ok(inspect_str(th(), r));
        raise(vm().c.range_error, &format!("{d} out of range"));
    }
    Value::NIL
}

// ---- Marshal / misc -------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_marshal_dump(v: Value, port: Value) -> Value {
    let a = if port.is_nil() { vec![v] } else { vec![v, port] };
    ok(call(th(), vm().c.marshal, intern("dump"), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_marshal_load(port: Value) -> Value {
    ok(call(th(), vm().c.marshal, intern("load"), &[port]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_marshal_define_compat(_n: Value, _o: Value, _d: *const c_void, _l: *const c_void) {}
#[no_mangle]
pub unsafe extern "C" fn rb_f_sprintf(argc: c_int, argv: *const Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("format"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_instance_exec(argc: c_int, argv: *const Value, o: Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), o, intern("instance_exec"), vals(argv, argc), blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_new_str(s: Value, opts: c_int) -> Value {
    ok(call(th(), vm().c.regexp, intern("new"), &[s, Value::fixnum(opts as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_new(p: *const c_char, n: c_long, opts: c_int) -> Value {
    rb_reg_new_str(crate::string::rb_utf8_str_new(p, n), opts)
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_regcomp(s: Value) -> Value {
    rb_reg_new_str(s, 0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_match(re: Value, s: Value) -> Value {
    ok(call(th(), re, intern("=~"), &[s]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_nth_match(n: c_int, m: Value) -> Value {
    if m.is_nil() {
        return Value::NIL;
    }
    ok(call(th(), m, intern("[]"), &[Value::fixnum(n as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_last_match(m: Value) -> Value {
    rb_reg_nth_match(0, m)
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_backref_number(m: Value, b: Value) -> c_int {
    let _ = m;
    if b.is_fixnum() { b.as_fixnum() as c_int } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_options(re: Value) -> c_int {
    ok(call(th(), re, intern("options"), &[])).as_fixnum() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_enumeratorize(obj: Value, meth: Value, argc: c_int, argv: *const Value) -> Value {
    let mut a = vec![meth];
    a.extend_from_slice(vals(argv, argc));
    ok(call(th(), obj, intern("to_enum"), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enumeratorize_with_size(obj: Value, meth: Value, argc: c_int, argv: *const Value, _sz: *const c_void) -> Value {
    rb_enumeratorize(obj, meth, argc, argv)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enumeratorize_with_size_kw(obj: Value, meth: Value, argc: c_int, argv: *const Value, _sz: *const c_void, _kw: c_int) -> Value {
    rb_enumeratorize(obj, meth, argc, argv)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_current_meth() -> Value {
    let me = (*th().head.frame).data;
    if is_internal(me, INT_ME) { rme(me).name } else { Value::NIL }
}
#[no_mangle]
pub unsafe extern "C" fn ruby_snprintf_(_b: *mut c_char, _n: usize, _f: *const c_char) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn ruby_strdup(s: *const c_char) -> *mut c_char {
    let b = cbytes(s);
    let p = crate::data::ruby_xmalloc(b.len() + 1) as *mut u8;
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    *p.add(b.len()) = 0;
    p as *mut c_char
}
#[no_mangle]
pub unsafe extern "C" fn ruby_strtoul(s: *const c_char, end: *mut *mut c_char, base: c_int) -> std::ffi::c_ulong {
    extern "C" {
        fn strtoul(s: *const c_char, e: *mut *mut c_char, b: c_int) -> std::ffi::c_ulong;
    }
    strtoul(s, end, base)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_strtod(s: *const c_char, end: *mut *mut c_char) -> f64 {
    extern "C" {
        fn strtod(s: *const c_char, e: *mut *mut c_char) -> f64;
    }
    strtod(s, end)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_scan_hex(s: *const c_char, len: usize, ret: *mut usize) -> std::ffi::c_ulong {
    let b = std::slice::from_raw_parts(s as *const u8, len);
    let mut v: u64 = 0;
    let mut n = 0;
    for &c in b {
        match (c as char).to_digit(16) {
            Some(d) => {
                v = v * 16 + d as u64;
                n += 1;
            }
            None => break,
        }
    }
    *ret = n;
    v
}
#[no_mangle]
pub unsafe extern "C" fn ruby_scan_oct(s: *const c_char, len: usize, ret: *mut usize) -> std::ffi::c_ulong {
    let b = std::slice::from_raw_parts(s as *const u8, len);
    let mut v: u64 = 0;
    let mut n = 0;
    for &c in b {
        match (c as char).to_digit(8) {
            Some(d) => {
                v = v * 8 + d as u64;
                n += 1;
            }
            None => break,
        }
    }
    *ret = n;
    v
}
#[no_mangle]
pub unsafe extern "C" fn ruby_qsort(base: *mut c_void, n: usize, size: usize, cmp: *const c_void, d: *mut c_void) {
    // insertion sort over raw elements (qsort_r-style comparator)
    let f: unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> c_int = std::mem::transmute(cmp);
    let b = base as *mut u8;
    let mut tmp = vec![0u8; size];
    for i in 1..n {
        std::ptr::copy_nonoverlapping(b.add(i * size), tmp.as_mut_ptr(), size);
        let mut j = i;
        while j > 0 && f(b.add((j - 1) * size) as *const c_void, tmp.as_ptr() as *const c_void, d) > 0 {
            std::ptr::copy_nonoverlapping(b.add((j - 1) * size), b.add(j * size), size);
            j -= 1;
        }
        std::ptr::copy_nonoverlapping(tmp.as_ptr(), b.add(j * size), size);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_ruby_verbose() -> Value {
    gvar_raw("$VERBOSE")
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_ruby_debug() -> Value {
    gvar_raw("$DEBUG")
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_ruby_verbose_ptr() -> *mut Value {
    static mut V: Value = Value::NIL;
    V = gvar_raw("$VERBOSE");
    &raw mut V
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_ruby_debug_ptr() -> *mut Value {
    static mut D: Value = Value::FALSE;
    D = gvar_raw("$DEBUG");
    &raw mut D
}
#[no_mangle]
pub unsafe extern "C" fn ruby_scan_digits(s: *const c_char, len: isize, base: c_int, retlen: *mut usize, overflow: *mut c_int) -> std::ffi::c_ulong {
    let n = if len < 0 { cbytes(s).len() } else { len as usize };
    let b = std::slice::from_raw_parts(s as *const u8, n);
    let mut v: u64 = 0;
    let mut i = 0;
    *overflow = 0;
    while i < n {
        let c = b[i];
        if c == b'_' && i > 0 && i + 1 < n && b[i - 1] != b'_' {
            i += 1;
            continue;
        }
        match (c as char).to_digit(base as u32) {
            Some(d) => match v.checked_mul(base as u64).and_then(|x| x.checked_add(d as u64)) {
                Some(x) => v = x,
                None => *overflow = 1,
            },
            None => break,
        }
        i += 1;
    }
    *retlen = i;
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_copy_generic_ivar(dst: Value, src: Value) {
    if dst.is_heap() && src.is_heap() {
        ivar_copy(dst, src);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_match_busy(_m: Value) {}
#[no_mangle]
pub unsafe extern "C" fn rb_str_format(argc: c_int, argv: *const Value, fmt: Value) -> Value {
    let mut a = vec![fmt];
    a.extend_from_slice(vals(argv, argc));
    ok(call(th(), vm().c.kernel, intern("format"), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_eof_error() -> ! {
    raise(vm().c.eof_error, "end of file reached")
}
#[no_mangle]
pub unsafe extern "C" fn rb_opts_exception_p(opts: Value, default: c_int) -> c_int {
    if !is_hash(opts) {
        return default;
    }
    match ok(hash_get(th(), opts, intern("exception"))) {
        Some(v) if v == Value::TRUE => 1,
        Some(v) if v == Value::FALSE => 0,
        Some(v) => {
            let s = ok(inspect_str(th(), v));
            raise(vm().c.argument_error, &format!("expected true or false as exception: {s}"))
        }
        None => default,
    }
}
/// rb_get_path (file.c): `to_path` if the object has it, then a String (prism's extension).
#[no_mangle]
pub unsafe extern "C" fn rb_get_path(v: Value) -> Value {
    if is_string(v) {
        return v;
    }
    let t = th();
    let v = if ok(call(t, v, intern("respond_to?"), &[intern("to_path")])).truthy() { ok(call(t, v, intern("to_path"), &[])) } else { v };
    crate::string::rb_str_to_str(v)
}
/// rb_str_encode_ospath: file names are bytes on Linux, no transcoding.
#[no_mangle]
pub unsafe extern "C" fn rb_str_encode_ospath(s: Value) -> Value {
    s
}
/// version.c globals (ruby/version.h).
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static ruby_version: [u8; 6] = *b"4.0.0\0";
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static ruby_release_date: [u8; 11] = *b"2025-12-25\0";
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static ruby_platform: [u8; 13] = *b"x86_64-linux\0";
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static ruby_patchlevel: c_int = 0;
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static ruby_api_version: [c_int; 3] = [4, 0, 0];
