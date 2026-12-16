//! Threads/GVL, mutexes, IO, Time, Struct, Range, Marshal, Ractor no-ops
//! and other small parts of the API.
use crate::jmp::{catch, ok, raise};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_char, c_int, c_long, c_void};

// ---- threads / GVL --------------------------------------------------------------------
extern "C" {
    fn __errno_location() -> *mut c_int;
}
/// Runs a GVL-free function. Ruby threads are green threads on one OS thread, so a
/// blocking call made in place (nio4r's patched libev wraps epoll_wait in this; puma's
/// reactor) would freeze every other Ruby thread. The function therefore runs on a
/// helper OS thread (it must not touch Ruby objects - that is the API contract) while
/// the calling Ruby thread waits in the scheduler on a socketpair the helper signals.
/// An interrupt (Thread#raise/kill) calls the unblocking function (unless RUBY_UBF_IO
/// or NULL), waits for the call to finish, then raises. errno is carried back.
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_without_gvl(f: *const c_void, d1: *mut c_void, ubf: *const c_void, d2: *mut c_void) -> *mut c_void {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    let t = th();
    let g: unsafe extern "C" fn(*mut c_void) -> *mut c_void = std::mem::transmute(f);
    let pair = std::os::unix::net::UnixStream::pair();
    let Ok((mut rd, wr)) = pair else {
        // no fds left: call in place as before
        jdruby_gc::blocking_enter(t.head_ptr());
        let r = g(d1);
        jdruby_gc::blocking_leave(t.head_ptr());
        return r;
    };
    let (fa, da) = (f as usize, d1 as usize);
    let h = std::thread::spawn(move || {
        let g: unsafe extern "C" fn(*mut c_void) -> *mut c_void = unsafe { std::mem::transmute(fa as *const c_void) };
        let r = unsafe { g(da as *mut c_void) } as usize;
        let e = unsafe { *__errno_location() };
        let _ = std::io::Write::write_all(&mut &wr, &[1]);
        (r, e)
    });
    let fd = rd.as_raw_fd();
    let mut interrupted = false;
    loop {
        match sched_wait_fd(t, fd, 1 /* POLLIN */, None) {
            Ok(_) => break,
            Err(_) => {
                if !interrupted {
                    interrupted = true;
                    let p = ubf as isize;
                    if p != 0 && p != -1 {
                        let u: unsafe extern "C" fn(*mut c_void) = std::mem::transmute(ubf);
                        u(d2);
                    }
                }
                // keep the pending exception; the call must finish before we raise
                let exc = t.clear_pending();
                let mut b = [0u8; 1];
                let _ = rd.read(&mut b);
                t.head.pending = exc;
                break;
            }
        }
    }
    let (r, e) = h.join().unwrap_or((0, 0));
    *__errno_location() = e;
    if interrupted {
        throw_pending();
    }
    r as *mut c_void
}
fn throw_pending() -> ! {
    ok::<()>(Err(Exc));
    unreachable!()
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_without_gvl2(f: *const c_void, d1: *mut c_void, u: *const c_void, d2: *mut c_void) -> *mut c_void {
    rb_thread_call_without_gvl(f, d1, u, d2)
}
#[no_mangle]
pub unsafe extern "C" fn rb_nogvl(f: *const c_void, d1: *mut c_void, u: *const c_void, d2: *mut c_void, _fl: c_int) -> *mut c_void {
    rb_thread_call_without_gvl(f, d1, u, d2)
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_call_with_gvl(f: *const c_void, d: *mut c_void) -> *mut c_void {
    let t = th();
    jdruby_gc::blocking_leave(t.head_ptr());
    let g: unsafe extern "C" fn(*mut c_void) -> *mut c_void = std::mem::transmute(f);
    let r = g(d);
    jdruby_gc::blocking_enter(t.head_ptr());
    r
}
#[no_mangle]
pub unsafe extern "C" fn ruby_thread_has_gvl_p() -> c_int {
    1
}
#[no_mangle]
pub unsafe extern "C" fn ruby_native_thread_p() -> c_int {
    1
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
    ok(call(th(), vm().c.thread, intern("current"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_main() -> Value {
    ok(call(th(), vm().c.thread, intern("main"), &[]))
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
pub unsafe extern "C" fn rb_thread_schedule() {}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_check_ints() {}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_interrupted(_t: Value) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_alone() -> c_int {
    1
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wait_fd(fd: c_int) -> c_int {
    let _ = jdruby_runtime::sched_wait_fd(th(), fd, 1, None);
    1
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_fd_writable(fd: c_int) -> c_int {
    let _ = jdruby_runtime::sched_wait_fd(th(), fd, 4, None);
    1
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_sleep(sec: c_int) {
    std::thread::sleep(std::time::Duration::from_secs(sec.max(0) as u64));
}
#[repr(C)]
pub struct Timeval {
    sec: i64,
    usec: i64,
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wait_for(tv: Timeval) {
    std::thread::sleep(std::time::Duration::from_micros((tv.sec * 1_000_000 + tv.usec).max(0) as u64));
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_run(t: Value) -> Value {
    t
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_wakeup(t: Value) -> Value {
    t
}
#[no_mangle]
pub unsafe extern "C" fn rb_thread_create(f: *const c_void, arg: *mut c_void) -> Value {
    let _ = catch(|| {
        let g: unsafe extern "C" fn(*mut c_void) -> Value = std::mem::transmute(f);
        g(arg)
    });
    Value::NIL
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

// ---- Ractor (single ractor: everything is shareable) ------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_ext_ractor_safe(_f: bool) {}
#[no_mangle]
pub unsafe extern "C" fn rb_ext_resolve_symbol(_f: *const c_char, _s: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_main_p_() -> c_int {
    1
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_shareable_p(_v: Value) -> c_int {
    1
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_make_shareable(v: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_make_shareable_copy(v: Value) -> Value {
    v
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
static mut RLOCALS: Vec<(usize, *mut c_void)> = Vec::new();
#[repr(C)]
pub struct RactorLocalKey {
    pub id: usize,
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr_newkey(_t: *const c_void) -> *mut RactorLocalKey {
    Box::into_raw(Box::new(RactorLocalKey { id: RLOCALS.len() + 1 }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr(k: *mut RactorLocalKey) -> *mut c_void {
    RLOCALS.iter().find(|(i, _)| *i == (*k).id).map(|x| x.1).unwrap_or(std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr_set(k: *mut RactorLocalKey, p: *mut c_void) {
    RLOCALS.retain(|(i, _)| *i != (*k).id);
    RLOCALS.push(((*k).id, p));
}
static mut RVALS: Vec<(usize, Value)> = Vec::new();
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_newkey() -> *mut RactorLocalKey {
    Box::into_raw(Box::new(RactorLocalKey { id: 1_000_000 + RVALS.len() + 1 }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value(k: *mut RactorLocalKey) -> Value {
    RVALS.iter().find(|(i, _)| *i == (*k).id).map(|x| x.1).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_lookup(k: *mut RactorLocalKey, out: *mut Value) -> bool {
    match RVALS.iter().find(|(i, _)| *i == (*k).id) {
        Some(x) => {
            *out = x.1;
            true
        }
        None => false,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_set(k: *mut RactorLocalKey, v: Value) {
    RVALS.retain(|(i, _)| *i != (*k).id);
    RVALS.push(((*k).id, v));
    crate::data::rb_gc_register_mark_object(v);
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
    ok(call(th(), io, intern("to_io"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_io(io: Value) -> Value {
    if io.is_heap() && is_kind(io, Kind::Io) {
        return io;
    }
    ok(call_opt(th(), io, intern("to_io"), &[])).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_taint_check(io: Value) -> Value {
    io
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_descriptor(io: Value) -> c_int {
    ok(call(th(), io, intern("fileno"), &[])).as_fixnum() as c_int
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
/// `rb_io_t` as include/ruby/io.h lays it out (fields an extension reads).
#[repr(C)]
pub struct RbIoT {
    self_: Value,
    stdio_file: *mut c_void,
    fd: c_int,
    mode: c_int,
    pathv: Value,
    enc: *mut c_void,
    enc2: *mut c_void,
    ecflags: c_int,
    ecopts: Value,
}
static mut FPTRS: Vec<(u64, *mut RbIoT)> = Vec::new();
/// GetOpenFile/RB_IO_POINTER: a stable `rb_io_t` per IO object (one per object,
/// refreshed on every call: fd, readable/writable mode, path). jdruby IO objects
/// keep their state in Rust, so this is a snapshot for code that reads `fptr->fd`.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_io_fptr(io: Value) -> *mut RbIoT {
    let t = th();
    let io = if io.is_heap() && is_kind(io, Kind::Io) { io } else { ok(call(t, io, intern("to_io"), &[])) };
    let list = &mut *(&raw mut FPTRS);
    let p = match list.iter().find(|e| e.0 == io.0) {
        Some(e) => e.1,
        None => {
            let b = Box::into_raw(Box::new(RbIoT { self_: io, stdio_file: std::ptr::null_mut(), fd: -1, mode: 0, pathv: Value::NIL, enc: std::ptr::null_mut(), enc2: std::ptr::null_mut(), ecflags: 0, ecopts: Value::NIL }));
            list.push((io.0, b));
            b
        }
    };
    if ok(call(t, io, intern("closed?"), &[])).truthy() {
        raise(vm().c.io_error, "closed stream");
    }
    let f = &mut *p;
    f.fd = ok(call(t, io, intern("fileno"), &[])).as_fixnum() as c_int;
    // FMODE_READABLE|FMODE_WRITABLE|FMODE_SYNC; ext code only tests these bits
    f.mode = 0x1 | 0x2 | if ok(call(t, io, intern("sync"), &[])).truthy() { 0x8 } else { 0 };
    p
}
/// io.c rb_io_set_nonblock: O_NONBLOCK on the descriptor (was a no-op macro: nio4r
/// ByteBuffer#read_from then blocked the whole VM in read(2)). compat5
#[no_mangle]
pub unsafe extern "C" fn rb_io_set_nonblock(f: *mut RbIoT) {
    if f.is_null() || (*f).fd < 0 {
        return;
    }
    extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }
    // Linux: F_GETFL 3, F_SETFL 4, O_NONBLOCK 0o4000
    let fd = (*f).fd;
    let fl = fcntl(fd, 3);
    if fl >= 0 && fl & 0o4000 == 0 {
        fcntl(fd, 4, fl | 0o4000);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_closed_(io: Value) {
    let _ = io;
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_readable_(io: Value) {
    let _ = io;
}
#[no_mangle]
pub unsafe extern "C" fn rb_io_check_writable_(io: Value) {
    let _ = io;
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
/// ready events, 0 on timeout, -1 when interrupted; other green threads run meanwhile.
#[no_mangle]
pub unsafe extern "C" fn rb_wait_for_single_fd(fd: c_int, ev: c_int, tv: *mut c_void) -> c_int {
    let dl = if tv.is_null() {
        None
    } else {
        let p = tv as *const i64;
        let d = std::time::Duration::from_secs((*p).max(0) as u64) + std::time::Duration::from_micros((*p.add(1)).max(0) as u64);
        Some(std::time::Instant::now() + d)
    };
    match jdruby_runtime::sched_wait_fd(th(), fd, ev as i16, dl) {
        Ok(r) => {
            let r = r as c_int;
            if r & 0x38 != 0 { ev } else { r & ev }
        }
        Err(_) => -1,
    }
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
