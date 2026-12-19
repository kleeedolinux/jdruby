//! Stack-switching coroutines (the machinery under `Fiber` and external
//! `Enumerator#next`).
//!
//! Each coroutine runs on its own mmap'ed stack (with a guard page) and is
//! switched to with a small assembly routine (`jd_coro_switch`, x86_64 SysV
//! and aarch64 AAPCS: callee-saved registers are pushed on the old stack,
//! its stack pointer stored, the new one loaded). GC integration: while a
//! coroutine runs, the thread's conservative scan covers its stack
//! (`jdruby_gc::set_stack_base`); every suspended stack, including the
//! root (thread) stack, is registered with `jdruby_gc::stack_range_set`,
//! fibers' ranges owned by their Fiber object so an abandoned suspended
//! fiber can be collected (its payload Drop unmaps the stack).
//!
//! Thread state that is per coroutine (`frame` chain, `stack_limit`,
//! `catch_tags`, `iter_stack`, `$!`) is swapped on every switch. The pending
//! exception (`head.pending`) propagates to the resumer as `Err(Exc)`.
//!
//! API: [`coro_new`], [`coro_resume`], [`coro_yield`], [`coro_alive`],
//! [`coro_current`], [`coro_payload`] (fiber-local storage `locals`).
use crate::*;
use jdruby_gc::Visitor;

/// Body of a coroutine: `data` given at creation, `arg` = first resume value.
pub type CoroFn = fn(th: &mut Thread, data: Value, arg: Value) -> R;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CoroState {
    Created,
    Running,
    Suspended,
    Done,
}

/// Per-context thread state, parked while the context is not running. The
/// builtin rooting state (`rooting`, `temps`, `roots`: see `vm::Thread`) is
/// per context too: a context suspended inside a builtin keeps Values only
/// in its temps/roots, and the resumer's own builtin returning truncates the
/// thread's lists to *its* mark (a shared list lost the suspended context's
/// entries, which were then collected while still in use).
struct Saved {
    frame: *mut Frame,
    stack_limit: usize,
    catch_tags: Vec<Value>,
    iter_stack: Vec<Value>,
    rooting: bool,
    temps: crate::vm::RootList,
    roots: crate::vm::RootList,
    /// `$!` is per execution context (CRuby ec->errinfo): a new thread or fiber
    /// starts with nil and does not see its creator's or another thread's (compat5)
    errinfo: Value,
    /// C jump targets point into this stack and must disappear with it,
    /// even if a suspended Fiber is abandoned without returning from C.
    capi_buffers: Vec<*mut std::ffi::c_void>,
    /// Non-exception exit saved by rb_protect. Exceptions live in errinfo.
    protected_tag: Value,
    /// Addresses into this stack while a TracePoint callback is running.
    trace: crate::entry::TraceContext,
}
impl Saved {
    fn empty() -> Saved {
        Saved::new(std::ptr::null_mut(), 0)
    }
    fn new(frame: *mut Frame, stack_limit: usize) -> Saved {
        // a coroutine body starts in Rust code (rooting on, like a builtin)
        Saved {
            frame, stack_limit, catch_tags: Vec::new(), iter_stack: Vec::new(), rooting: true,
            temps: Default::default(), roots: Default::default(), errinfo: Value::NIL,
            capi_buffers: Vec::new(), protected_tag: Value::NIL,
            trace: Default::default(),
        }
    }
    fn visit(&self, v: &mut Visitor) {
        v.visit_value(self.errinfo);
        v.visit_value(self.protected_tag);
        for &x in self.catch_tags.iter().chain(self.iter_stack.iter()).chain(self.temps.iter()).chain(self.roots.iter()) {
            v.visit_value(x);
        }
    }
}

pub struct Coro {
    stack_lo: usize,
    stack_size: usize,
    /// Saved stack pointer while suspended (or before the first resume).
    sp: usize,
    pub state: CoroState,
    f: CoroFn,
    /// The initial block and arguments are released on termination.
    pub data: Value,
    /// A finished Thread still supports repeated join/value calls. Keep
    /// the result with its context, not in the scheduler's global roots.
    pub(crate) thread_result: Option<Result<Value, Value>>,
    /// Value passed by the last resume/yield, or the final result.
    transfer: Value,
    /// `Err` result of the body (the exception is pending on the thread).
    failed: bool,
    /// Coroutine that resumed this one (null = the root stack).
    resumer: *mut Coro,
    /// A green thread whose Fiber blocked (`coro_park`): the innermost coroutine of
    /// its chain, switched to when the thread is resumed next.
    parked: *mut Coro,
    /// The Fiber object owning this payload.
    pub owner: Value,
    /// Fiber-local storage (`Fiber[]`, `Thread#[]` per fiber): a Hash or nil.
    pub locals: Value,
    /// Ractor identity survives fiber suspension. Use the monotonic
    /// number so methods cannot retain a dead Ractor or reuse its address.
    pub ractor_id: usize,
    /// Per-coroutine thread state while not running.
    saved: Saved,
}
impl Payload for Coro {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.data);
        if let Some(Ok(value) | Err(value)) = &mut self.thread_result {
            v.visit_slot(value);
        }
        v.visit_slot(&mut self.transfer);
        v.visit_slot(&mut self.locals);
        self.saved.visit(v);
        if !self.parked.is_null() {
            v.visit_value(unsafe { (*self.parked).owner });
        }
    }
}
impl Drop for Coro {
    fn drop(&mut self) {
        jdruby_gc::stack_range_remove(self as *mut Coro as usize);
        self.release_stack();
    }
}
impl Coro {
    fn release_stack(&mut self) {
        if self.stack_lo != 0 {
            unsafe { munmap(self.stack_lo as *mut u8, self.stack_size) };
            self.stack_lo = 0;
            self.sp = 0;
        }
    }
    // Called only for a never-started coroutine or after switching to
    // the resumer. A retained Thread/Fiber can outlive its native stack.
    fn finish(&mut self) {
        debug_assert_eq!(self.state, CoroState::Done);
        self.saved = Saved::empty();
        self.data = Value::NIL;
        self.transfer = Value::NIL;
        self.resumer = std::ptr::null_mut();
        self.release_stack();
    }
}

/// Killing a Fiber before its first resume does not execute the block.
pub fn coro_cancel_created(v: Value) {
    if let Some(c) = coro_payload(v).filter(|c| c.state == CoroState::Created) {
        c.state = CoroState::Done;
        c.finish();
    }
}

extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
}
const PROT_NONE: i32 = 0;
const PROT_RW: i32 = 3;
#[cfg(target_os = "linux")]
const MAP_FLAGS: i32 = 0x02 | 0x20 | 0x20000; // PRIVATE | ANONYMOUS | STACK
#[cfg(not(target_os = "linux"))]
const MAP_FLAGS: i32 = 0x02 | 0x1000; // PRIVATE | ANON (BSD/macOS)
const GUARD: usize = 64 << 10;

/// Coroutine stack size (JDRUBY_FIBER_STACK_KB, default 1 MiB).
fn stack_size() -> usize {
    std::env::var("JDRUBY_FIBER_STACK_KB")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .map(|k| k.saturating_mul(1024).max(128 << 10))
        .unwrap_or(1 << 20)
}

#[cfg(all(target_arch = "x86_64", not(windows)))]
std::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".globl jd_coro_switch",
    "jd_coro_switch:",
    "push rbp",
    "push rbx",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "sub rsp, 8",
    "stmxcsr [rsp]",
    "fnstcw [rsp + 4]",
    "mov [rdi], rsp",
    "mov rsp, rsi",
    "ldmxcsr [rsp]",
    "fldcw [rsp + 4]",
    "add rsp, 8",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbx",
    "pop rbp",
    "mov rax, rdx",
    "ret",
    ".p2align 4",
    ".globl jd_coro_boot",
    "jd_coro_boot:",
    "mov rdi, rax",
    "call {main}",
    "ud2",
    main = sym coro_main,
);
#[cfg(target_arch = "aarch64")]
std::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".globl jd_coro_switch",
    "jd_coro_switch:",
    "sub sp, sp, #176",
    "stp x19, x20, [sp, #0]",
    "stp x21, x22, [sp, #16]",
    "stp x23, x24, [sp, #32]",
    "stp x25, x26, [sp, #48]",
    "stp x27, x28, [sp, #64]",
    "stp x29, x30, [sp, #80]",
    "stp d8, d9, [sp, #96]",
    "stp d10, d11, [sp, #112]",
    "stp d12, d13, [sp, #128]",
    "stp d14, d15, [sp, #144]",
    "mov x9, sp",
    "str x9, [x0]",
    "mov sp, x1",
    "ldp x19, x20, [sp, #0]",
    "ldp x21, x22, [sp, #16]",
    "ldp x23, x24, [sp, #32]",
    "ldp x25, x26, [sp, #48]",
    "ldp x27, x28, [sp, #64]",
    "ldp x29, x30, [sp, #80]",
    "ldp d8, d9, [sp, #96]",
    "ldp d10, d11, [sp, #112]",
    "ldp d12, d13, [sp, #128]",
    "ldp d14, d15, [sp, #144]",
    "add sp, sp, #176",
    "mov x0, x2",
    "ret",
    ".p2align 4",
    ".globl jd_coro_boot",
    "jd_coro_boot:",
    "bl {main}",
    "brk #1",
    main = sym coro_main,
);
extern "C" {
    /// Saves the current context into `*save_sp`, switches to `to_sp`, and
    /// returns `arg` on the other side (the value passed by the next switch
    /// back when it returns here).
    fn jd_coro_switch(save_sp: *mut usize, to_sp: usize, arg: usize) -> usize;
    fn jd_coro_boot();
}

/// Currently running coroutine (null = the root stack of the thread).
static mut CURRENT: *mut Coro = std::ptr::null_mut();
/// Saved root context.
static mut ROOT_SP: usize = 0;
static mut ROOT_TOP: usize = 0;
static mut ROOT_SAVED: Option<Saved> = None;
/// Identity of the running coroutine (0 = the root stack).
pub fn coro_current_id() -> usize {
    unsafe { CURRENT as usize }
}

fn sp_of(c: *mut Coro) -> *mut usize {
    if c.is_null() { unsafe { &raw mut ROOT_SP } } else { unsafe { &raw mut (*c).sp } }
}
fn top_of(c: *mut Coro) -> usize {
    if c.is_null() { unsafe { ROOT_TOP } } else { unsafe { (*c).stack_lo + (*c).stack_size } }
}
fn saved_of(c: *mut Coro) -> &'static mut Saved {
    unsafe {
        if c.is_null() {
            (*(&raw mut ROOT_SAVED)).get_or_insert_with(Saved::empty)
        } else {
            &mut (*c).saved
        }
    }
}

pub(crate) fn trace_context() -> &'static mut crate::entry::TraceContext {
    &mut saved_of(unsafe { CURRENT }).trace
}

/// Jump targets are opaque here. Only the C API interprets a buffer, and
/// only while executing on the stack that owns it.
pub fn coro_capi_push(buffer: *mut std::ffi::c_void) {
    saved_of(unsafe { CURRENT }).capi_buffers.push(buffer);
}
pub fn coro_capi_pop(buffer: *mut std::ffi::c_void) {
    let top = saved_of(unsafe { CURRENT }).capi_buffers.pop();
    assert_eq!(top, Some(buffer));
}
pub fn coro_capi_top() -> Option<*mut std::ffi::c_void> {
    saved_of(unsafe { CURRENT }).capi_buffers.last().copied()
}
pub fn coro_capi_depth() -> usize {
    saved_of(unsafe { CURRENT }).capi_buffers.len()
}
pub fn coro_replace_protected_tag(value: Value) -> Value {
    let current = unsafe { CURRENT };
    if value.is_heap() {
        if current.is_null() {
            ROOTS_ONCE.call_once(|| jdruby_gc::add_root_provider(coro_roots));
        } else {
            wb(unsafe { (*current).owner }, value);
        }
    }
    std::mem::replace(&mut saved_of(current).protected_tag, value)
}

/// Switch from the running context `from` to `to`, passing `arg`.
unsafe fn switch(th: &mut Thread, from: *mut Coro, to: *mut Coro, arg: usize) -> usize {
    if from.is_null() {
        // leaving the root: its stack is the thread's registered one
        ROOT_TOP = jdruby_gc::stack_base();
    }
    // park the running context's thread state
    let s = saved_of(from);
    s.frame = th.head.frame;
    s.stack_limit = th.stack_limit;
    s.catch_tags = std::mem::take(&mut th.catch_tags);
    s.iter_stack = std::mem::take(&mut th.iter_stack);
    s.rooting = th.rooting;
    s.temps = std::mem::take(&mut th.temps);
    s.roots = std::mem::take(&mut th.roots);
    s.errinfo = th.errinfo;
    // (the lists carry their own young-pause prefixes: vm.rs RootList)
    if !from.is_null() {
        // the parked lists live in the Fiber's payload (traced by its hook):
        // an old Fiber must be retraced by the next young pause
        jdruby_gc::remember((*from).owner.as_ptr());
    }
    // install the target's
    let t = saved_of(to);
    th.head.frame = t.frame;
    th.stack_limit = t.stack_limit;
    th.catch_tags = std::mem::take(&mut t.catch_tags);
    th.iter_stack = std::mem::take(&mut t.iter_stack);
    th.rooting = t.rooting;
    th.temps = std::mem::take(&mut t.temps);
    th.roots = std::mem::take(&mut t.roots);
    th.errinfo = std::mem::replace(&mut t.errinfo, Value::NIL);
    CURRENT = to;
    let to_sp = *sp_of(to);
    let r = jd_coro_switch(sp_of(from), to_sp, arg);
    // back in `from`: whoever switched to us already parked its own state
    after_switch_in(from);
    r
}
/// Runs on the stack just switched to: fix the GC's view of the stacks.
unsafe fn after_switch_in(me: *mut Coro) {
    jdruby_gc::stack_range_remove(me as usize);
    jdruby_gc::set_stack_base(top_of(me));
    // the context that switched to us is suspended now (or finished)
    let prev = LAST_FROM;
    if prev != me {
        if prev.is_null() {
            jdruby_gc::stack_range_set(0, std::ptr::null_mut(), ROOT_SP, ROOT_TOP);
        } else if (*prev).state != CoroState::Done {
            jdruby_gc::stack_range_set(prev as usize, (*prev).owner.as_ptr(), (*prev).sp, top_of(prev));
        } else {
            jdruby_gc::stack_range_remove(prev as usize);
        }
    }
}
static mut LAST_FROM: *mut Coro = std::ptr::null_mut();

unsafe fn switch_to(th: &mut Thread, to: *mut Coro, arg: usize) -> usize {
    let from = CURRENT;
    LAST_FROM = from;
    let r = switch(th, from, to, arg);
    r
}

extern "C" fn coro_main(c: *mut Coro) -> ! {
    unsafe {
        after_switch_in(c);
        let th = main_thread();
        let (f, data, arg) = ((*c).f, (*c).data, (*c).transfer);
        let r = f(th, data, arg);
        let c = &mut *c;
        c.state = CoroState::Done;
        match r {
            Ok(v) => {
                c.transfer = v;
                c.failed = false;
            }
            Err(_) => {
                c.transfer = Value::NIL;
                c.failed = true;
            }
        }
        // this context's builtin rooting lists die with it
        th.temps = Default::default();
        th.roots = Default::default();
        let to = c.resumer;
        LAST_FROM = c;
        switch(th, c, to, 0);
        // a finished coroutine is never switched to again
        std::process::abort()
    }
}

/// GC roots: the running coroutine and its resumer chain stay alive even if
/// no Ruby reference remains (their stacks are in use).
unsafe fn coro_roots(v: &mut Visitor) {
    if let Some(s) = (*(&raw const ROOT_SAVED)).as_ref() {
        if CURRENT.is_null() {
            // The root stack can have a pending C tag before the first Fiber.
            v.visit_value(s.protected_tag);
        } else {
            // The root context is parked (builtin temps/roots, iterations).
            s.visit(v);
        }
    }
    let mut c = CURRENT;
    while !c.is_null() {
        v.visit_value((*c).owner);
        c = (*c).resumer;
    }
}
static ROOTS_ONCE: std::sync::Once = std::sync::Once::new();

/// Ruby allocates the Fiber wrapper before invoking #initialize, which
/// subclasses may override. No coroutine stack exists until super runs.
struct EmptyFiber;
impl Payload for EmptyFiber {}
pub fn coro_alloc(class: Value) -> Value {
    typed_new(class, Kind::Fiber, Box::new(EmptyFiber))
}

/// New coroutine object of class `class` (Kind::Fiber) running `f(th, data, arg)`.
pub fn coro_new(class: Value, f: CoroFn, data: Value) -> Value {
    coro_try_new(class, f, data).expect("cannot allocate a coroutine stack")
}
pub(crate) fn coro_try_new(class: Value, f: CoroFn, data: Value) -> Option<Value> {
    let v = coro_alloc(class);
    let coro = new_stack(v, f, data)?;
    rtyped(v).p = Some(Box::new(coro));
    wb(v, data);
    Some(v)
}

/// Install a stack only on an uninitialized wrapper. In particular, never
/// replace a running, parked or terminated coroutine's native context.
pub fn coro_initialize(th: &mut Thread, v: Value, f: CoroFn, data: Value) -> R<()> {
    if !is_kind(v, Kind::Fiber) || typed::<EmptyFiber>(v).is_none() {
        return Err(th.runtime_error("cannot initialize twice"));
    }
    let Some(coro) = new_stack(v, f, data) else {
        return Err(fiber_error(th, "can't allocate fiber stack"));
    };
    rtyped(v).p = Some(Box::new(coro));
    wb(v, data);
    Ok(())
}
fn new_stack(owner: Value, f: CoroFn, data: Value) -> Option<Coro> {
    ROOTS_ONCE.call_once(|| jdruby_gc::add_root_provider(coro_roots));
    let size = stack_size();
    if size > isize::MAX as usize {
        return None;
    }
    let lo = unsafe { mmap(std::ptr::null_mut(), size, PROT_RW, MAP_FLAGS, -1, 0) };
    if lo.is_null() || lo as isize == -1 {
        return None;
    }
    if unsafe { mprotect(lo, GUARD, PROT_NONE) } != 0 {
        unsafe { munmap(lo, size) };
        return None;
    }
    let lo = lo as usize;
    let top = (lo + size) & !15;
    // initial frame: jd_coro_switch "returns" into jd_coro_boot with arg = coro
    let sp;
    unsafe {
        #[cfg(target_arch = "x86_64")]
        {
            sp = top - 80;
            let w = sp as *mut u64;
            *w = 0x1F80 | (0x037F << 32); // mxcsr, x87 control word
            for i in 1..7 {
                *w.add(i) = 0; // r15 r14 r13 r12 rbx rbp
            }
            *w.add(7) = jd_coro_boot as usize as u64;
            *w.add(8) = 0;
            *w.add(9) = 0;
        }
        #[cfg(target_arch = "aarch64")]
        {
            sp = top - 176;
            let w = sp as *mut u64;
            for i in 0..22 {
                *w.add(i) = 0;
            }
            *w.add(11) = jd_coro_boot as usize as u64; // x30
        }
    }
    Some(Coro {
        stack_lo: lo,
        stack_size: size,
        sp,
        state: CoroState::Created,
        f,
        data,
        thread_result: None,
        transfer: Value::NIL,
        failed: false,
        resumer: std::ptr::null_mut(),
        parked: std::ptr::null_mut(),
        owner,
        locals: Value::NIL,
        ractor_id: current_ractor_id(),
        saved: Saved::new(std::ptr::null_mut(), lo + GUARD + (32 << 10)),
    })
}
pub fn coro_payload(v: Value) -> Option<&'static mut Coro> {
    if is_kind(v, Kind::Fiber) { typed::<Coro>(v) } else { None }
}
/// Innermost frame of a suspended coroutine (null if running or never started).
pub fn coro_saved_frame(v: Value) -> *mut Frame {
    if v == coro_current() {
        return std::ptr::null_mut();
    }
    if v.is_nil() {
        return unsafe { (*(&raw const ROOT_SAVED)).as_ref().map_or(std::ptr::null_mut(), |s| s.frame) };
    }
    coro_payload(v).filter(|c| c.state == CoroState::Suspended).map_or(std::ptr::null_mut(), |c| c.saved.frame)
}
/// An inactive thread may have yielded to the scheduler from a nested
/// fiber. Its parked context is kept alive by Coro::trace.
pub(crate) fn coro_parked(v: Value) -> Option<Value> {
    let parked = coro_payload(v)?.parked;
    if parked.is_null() { None } else { Some(unsafe { (*parked).owner }) }
}
/// The scheduler's driver may itself be a fiber of the main thread.
/// Only live resumer chains have rooted resumer pointers.
pub(crate) fn coro_driver(v: Value) -> Value {
    if !coro_in_chain(v) {
        return Value::NIL;
    }
    let driver = coro_payload(v).unwrap().resumer;
    if driver.is_null() { Value::NIL } else { unsafe { (*driver).owner } }
}
pub fn coro_alive(v: Value) -> bool {
    coro_payload(v).is_some_and(|c| c.state != CoroState::Done)
}
pub fn coro_state(v: Value) -> Option<CoroState> {
    coro_payload(v).map(|c| c.state)
}
/// Is `v` the running coroutine or one of its resumers (a green thread whose
/// body is running a Fiber right now)?
pub fn coro_in_chain(v: Value) -> bool {
    let Some(c) = coro_payload(v) else { return false };
    let cp: *mut Coro = c;
    let mut x = unsafe { CURRENT };
    while !x.is_null() {
        if x == cp {
            return true;
        }
        x = unsafe { (*x).resumer };
    }
    false
}
/// The running coroutine's object, or nil on the root stack.
pub fn coro_current() -> Value {
    let c = unsafe { CURRENT };
    if c.is_null() { Value::NIL } else { unsafe { (*c).owner } }
}
#[inline]
pub fn current_ractor_id() -> usize {
    let c = unsafe { CURRENT };
    if c.is_null() { 1 } else { unsafe { (*c).ractor_id } }
}
fn fiber_error(th: &mut Thread, msg: &str) -> Exc {
    let cls = const_get_own(vm().c.object, intern("FiberError")).filter(|v| v.is_heap()).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(cls, msg))
}

/// Resume `co` with `arg`: returns what it yields next, or its final value
/// when it finishes. Errors: exception raised inside (propagated), dead or
/// running fiber (FiberError).
pub fn coro_resume(th: &mut Thread, co: Value, arg: Value) -> R {
    let Some(c) = coro_payload(co) else { return Err(fiber_error(th, "not a fiber")) };
    match c.state {
        CoroState::Done => return Err(fiber_error(th, "attempt to resume a terminated fiber")),
        CoroState::Running => return Err(fiber_error(th, "attempt to resume the current fiber")),
        _ => {}
    }
    let cp: *mut Coro = c;
    let me = unsafe { CURRENT };
    // a fiber already in the resumer chain cannot be resumed (double resume)
    let mut x = me;
    while !x.is_null() {
        if x == cp {
            return Err(fiber_error(th, "attempt to resume a resuming fiber"));
        }
        x = unsafe { (*x).resumer };
    }
    c.resumer = me;
    c.transfer = arg;
    c.state = CoroState::Running;
    if !me.is_null() {
        unsafe { (*me).state = CoroState::Suspended };
    }
    // a thread parked inside one of its Fibers continues there
    let target = if c.parked.is_null() {
        cp
    } else {
        c.state = CoroState::Suspended;
        let f = std::mem::replace(&mut c.parked, std::ptr::null_mut());
        unsafe { (*f).state = CoroState::Running };
        f
    };
    unsafe { switch_to(th, target, target as usize) };
    if !me.is_null() {
        unsafe { (*me).state = CoroState::Running };
    }
    let c = unsafe { &mut *cp };
    let v = c.transfer;
    if c.state == CoroState::Done {
        c.finish();
        if c.failed {
            return Err(Exc);
        }
    }
    Ok(v)
}

/// Block a green thread `thread` whose code is running in one of its Fibers (the
/// running coroutine; `thread` is in its resumer chain): switch straight to the
/// thread's resumer (the scheduler driver), which sees the thread yield. The next
/// `coro_resume(thread)` continues here.
pub fn coro_park(th: &mut Thread, thread: Value) -> R<()> {
    let me = unsafe { CURRENT };
    let Some(t) = coro_payload(thread) else { return Err(fiber_error(th, "not a fiber")) };
    if me.is_null() || !coro_in_chain(thread) {
        return Err(fiber_error(th, "coro_park outside the thread"));
    }
    t.parked = me;
    t.transfer = Value::NIL;
    t.state = CoroState::Suspended;
    unsafe { (*me).state = CoroState::Suspended };
    let to = t.resumer;
    unsafe { switch_to(th, to, 0) };
    unsafe { (*me).state = CoroState::Running };
    Ok(())
}
/// Suspend the running coroutine, handing `v` to its resumer; returns the
/// value of the next resume.
pub fn coro_yield(th: &mut Thread, v: Value) -> R {
    let me = unsafe { CURRENT };
    if me.is_null() {
        return Err(fiber_error(th, "can't yield from root fiber"));
    }
    let c = unsafe { &mut *me };
    c.transfer = v;
    c.state = CoroState::Suspended;
    let to = c.resumer;
    unsafe { switch_to(th, to, 0) };
    let c = unsafe { &mut *me };
    c.state = CoroState::Running;
    let r = c.transfer;
    c.transfer = Value::NIL;
    Ok(r)
}
