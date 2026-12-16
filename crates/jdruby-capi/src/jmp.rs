//! Non-local exits for C code.
//!
//! JDRuby propagates exceptions by returning `Err(Exc)` (UNDEF in compiled
//! code) with the exception pending on the thread. C extensions instead
//! expect `rb_raise` never to return. The bridge:
//!
//! * Every transition runtime -> C (method bodies, allocators, block
//!   functions, `Init_*`, `rb_protect`/`rb_rescue`/`rb_ensure` bodies) runs
//!   through [`catch`], which saves callee-saved registers in a [`JmpBuf`]
//!   (hand-written `capi_try`, a minimal setjmp) and pushes it on `STACK`.
//! * `rb_raise` & co make the exception pending ([`raise_value`]) and call
//!   [`throw`], which longjmps (`capi_jump`) to the innermost buffer; `catch`
//!   then returns `Err(Exc)` and the runtime sees an ordinary pending
//!   exception.
//! * A C-API function that calls back into Ruby (`rb_funcall`, `rb_yield`)
//!   and gets `Err` calls [`throw`] (via [`ok`]) so the error continues
//!   to unwind the C frames.
//!
//! Invariants (soundness):
//! 1. Only C frames and frames of this crate that hold no values with
//!    destructors lie between a `catch` and a `throw`: every callback from
//!    Rust code into C goes through its own `catch`, so a jump never crosses
//!    runtime/compiled-Ruby frames. Errors from the runtime are converted to
//!    `throw` only at the outermost layer of an exported `extern "C"` fn.
//! 2. `catch` restores the runtime thread state that C-level code may have
//!    left inconsistent: frame chain head, scratch roots, catch tags and
//!    iteration stack lengths.
//! 3. The pending value (exception or break/throw tag) is never cleared by a
//!    jump; `rb_protect` moves it to `PROTECTED` and `rb_jump_tag` restores it.
use jdruby_runtime::*;
use std::ffi::c_void;

#[cfg(all(unix, target_arch = "x86_64"))]
std::arch::global_asm!(
    ".globl jdruby_capi_try",
    ".type jdruby_capi_try,@function",
    "jdruby_capi_try:",
    "mov [rdi], rbx",
    "mov [rdi+8], rbp",
    "mov [rdi+16], r12",
    "mov [rdi+24], r13",
    "mov [rdi+32], r14",
    "mov [rdi+40], r15",
    "lea rax, [rsp+8]",
    "mov [rdi+48], rax",
    "mov rax, [rsp]",
    "mov [rdi+56], rax",
    "sub rsp, 8",
    "mov rdi, rdx",
    "call rsi",
    "add rsp, 8",
    "xor eax, eax",
    "ret",
    ".size jdruby_capi_try, .-jdruby_capi_try",
    ".globl jdruby_capi_jump",
    ".type jdruby_capi_jump,@function",
    "jdruby_capi_jump:",
    "mov rbx, [rdi]",
    "mov rbp, [rdi+8]",
    "mov r12, [rdi+16]",
    "mov r13, [rdi+24]",
    "mov r14, [rdi+32]",
    "mov r15, [rdi+40]",
    "mov rsp, [rdi+48]",
    "mov eax, 1",
    "jmp qword ptr [rdi+56]",
    ".size jdruby_capi_jump, .-jdruby_capi_jump",
);

#[cfg(all(unix, target_arch = "aarch64"))]
std::arch::global_asm!(
    ".globl jdruby_capi_try",
    "jdruby_capi_try:",
    "stp x19, x20, [x0, #0]",
    "stp x21, x22, [x0, #16]",
    "stp x23, x24, [x0, #32]",
    "stp x25, x26, [x0, #48]",
    "stp x27, x28, [x0, #64]",
    "stp x29, x30, [x0, #80]",
    "mov x9, sp",
    "str x9, [x0, #96]",
    "stp d8, d9, [x0, #104]",
    "stp d10, d11, [x0, #120]",
    "stp d12, d13, [x0, #136]",
    "stp d14, d15, [x0, #152]",
    "stp x29, x30, [sp, #-16]!",
    "mov x0, x2",
    "blr x1",
    "ldp x29, x30, [sp], #16",
    "mov x0, #0",
    "ret",
    ".globl jdruby_capi_jump",
    "jdruby_capi_jump:",
    "ldp x19, x20, [x0, #0]",
    "ldp x21, x22, [x0, #16]",
    "ldp x23, x24, [x0, #32]",
    "ldp x25, x26, [x0, #48]",
    "ldp x27, x28, [x0, #64]",
    "ldp x29, x30, [x0, #80]",
    "ldr x9, [x0, #96]",
    "mov sp, x9",
    "ldp d8, d9, [x0, #104]",
    "ldp d10, d11, [x0, #120]",
    "ldp d12, d13, [x0, #136]",
    "ldp d14, d15, [x0, #152]",
    "mov x0, #1",
    "ret",
);

#[cfg(all(unix, target_arch = "aarch64"))]
type Regs = [u64; 21];
#[cfg(not(all(unix, target_arch = "aarch64")))]
type Regs = [u64; 8];

#[repr(C, align(16))]
struct Buf {
    regs: Regs,
}

#[cfg(all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))]
extern "C" {
    fn jdruby_capi_try(buf: *mut Buf, f: unsafe extern "C" fn(*mut c_void), data: *mut c_void) -> u64;
    fn jdruby_capi_jump(buf: *mut Buf) -> !;
}
#[cfg(not(all(unix, any(target_arch = "x86_64", target_arch = "aarch64"))))]
unsafe fn jdruby_capi_try(_buf: *mut Buf, f: unsafe extern "C" fn(*mut c_void), data: *mut c_void) -> u64 {
    f(data);
    0
}
#[cfg(not(all(unix, any(target_arch = "x86_64", target_arch = "aarch64"))))]
unsafe fn jdruby_capi_jump(_buf: *mut Buf) -> ! {
    eprintln!("jdruby: C API non-local exit unsupported on this platform");
    std::process::abort()
}

/// Innermost-last list of active `catch` buffers, each tagged with the coroutine
/// (green Thread / Fiber) whose native stack holds it. Coroutines interleave: a
/// C call that blocks (rb_thread_call_without_gvl -> sched_wait_fd) lets another
/// Thread enter C and push above it, so `throw` must pick the innermost buffer of
/// the RUNNING coroutine and `catch` removes only its own entry (compat7: pg
/// threads jumped onto another Thread's stack -> SIGSEGV, or found the list
/// truncated -> "exception raised outside of any Ruby->C call").
static mut STACK: Vec<(*mut Buf, usize)> = Vec::new();
/// Pending value saved by `rb_protect` (restored by `rb_jump_tag`).
pub static mut PROTECTED: Value = Value::NIL;

/// Number of active `catch` buffers of the running coroutine.
pub fn depth() -> usize {
    let me = coro_current_id();
    unsafe { (*(&raw const STACK)).iter().filter(|e| e.1 == me).count() }
}

struct Ctx<F: FnOnce() -> Value> {
    f: Option<F>,
    out: Value,
}
unsafe extern "C" fn run<F: FnOnce() -> Value>(d: *mut c_void) {
    let c = &mut *(d as *mut Ctx<F>);
    let f = c.f.take().unwrap();
    c.out = f();
}

/// Runs `f` (which calls C code) with a jump target. Returns `Err(Exc)` if C
/// raised (the exception is pending on the thread).
pub fn catch<F: FnOnce() -> Value>(f: F) -> R {
    let th = main_thread();
    let frame = th.head.frame;
    let nroots = th.roots.len();
    let ntags = th.catch_tags.len();
    let niter = th.iter_stack.len();
    let rooting = th.rooting;
    let mut buf = Buf { regs: [0; std::mem::size_of::<Regs>() / 8] };
    let mut ctx = Ctx { f: Some(f), out: Value::NIL };
    let me = coro_current_id();
    let bp: *mut Buf = &mut buf;
    unsafe { (*(&raw mut STACK)).push((bp, me)) };
    let jumped = unsafe { jdruby_capi_try(bp, run::<F>, &mut ctx as *mut Ctx<F> as *mut c_void) };
    unsafe {
        let s = &mut *(&raw mut STACK);
        if let Some(i) = s.iter().rposition(|e| e.0 == bp) {
            s.remove(i);
        }
    }
    if jumped != 0 {
        let th = main_thread();
        th.head.frame = frame;
        th.roots.truncate(nroots);
        th.catch_tags.truncate(ntags);
        th.iter_stack.truncate(niter);
        th.rooting = rooting;
        return Err(Exc);
    }
    if ctx.out.is_undef() {
        // C returned Qundef: treat as an error only if one is pending
        if !main_thread().head.pending.is_nil() {
            return Err(Exc);
        }
    }
    Ok(ctx.out)
}

/// Unwinds the C frames to the innermost `catch` (the pending value stays).
pub fn throw() -> ! {
    unsafe {
        let me = coro_current_id();
        match (*(&raw const STACK)).iter().rev().find(|e| e.1 == me) {
            Some(&(b, _)) => jdruby_capi_jump(b),
            None => {
                let th = main_thread();
                let e = th.head.pending;
                if is_exception(e) {
                    report_exception(th, e);
                }
                eprintln!("jdruby: C API: exception raised outside of any Ruby->C call");
                std::process::abort()
            }
        }
    }
}

/// Unwraps a runtime result inside an exported C-API function.
#[inline]
pub fn ok<T>(r: R<T>) -> T {
    match r {
        Ok(v) => v,
        Err(_) => throw(),
    }
}

/// Raises `cls` with `msg` from C.
pub fn raise(cls: Value, msg: &str) -> ! {
    let th = main_thread();
    let _ = th.raise(cls, msg);
    throw()
}
pub fn raise_exc(e: Value) -> ! {
    let th = main_thread();
    let _ = raise_value(th, e);
    throw()
}
