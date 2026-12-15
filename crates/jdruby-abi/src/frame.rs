//! Control frames and the compiled-function signature.

use crate::meta::FuncMeta;
use crate::value::Value;

/// Signature of every compiled Ruby method, block, class body and top-level
/// script, and of every native builtin registered with the runtime.
///
/// * `data` is the context object of the callee: the method entry for methods
///   (owner class, cref, visibility), the `Proc` for blocks (captured self,
///   env, cref, home method), the cref for class bodies.
/// * `blk` is the block passed by the caller (`nil` if none).
/// * Returns `Value::UNDEF` when an exception or non-local exit is pending.
pub type JdFn = unsafe extern "C" fn(
    th: *mut ThreadHead,
    self_: Value,
    argc: usize,
    argv: *const Value,
    blk: Value,
    data: Value,
) -> Value;

/// Prefix of the runtime thread structure that compiled code may touch.
#[repr(C)]
pub struct ThreadHead {
    /// Innermost active frame.
    pub frame: *mut Frame,
    /// Pending exception / non-local-exit object; meaningful only while a
    /// callee has returned `UNDEF`.
    pub pending: Value,
    /// Non-zero when the thread must call `jd_rt_poll` at the next safepoint
    /// (GC request, signal, `Thread#raise`, timer).
    pub interrupt: u64,
}
pub const THREAD_FRAME_OFFSET: usize = 0;
pub const THREAD_PENDING_OFFSET: usize = 8;
pub const THREAD_INTERRUPT_OFFSET: usize = 16;

/// One activation. Compiled code reserves it on the native stack, fills it and
/// links it into `ThreadHead::frame`; on exit it stores `prev` back. Frames
/// give the runtime `self`, the block, the lexical scope, backtraces and
/// `binding`; JDGC also treats every field as a root.
#[repr(C)]
pub struct Frame {
    pub prev: *mut Frame,
    pub self_: Value,
    /// Same object the function received as `data`.
    pub data: Value,
    pub blk: Value,
    /// Heap environment of this activation (`nil` when nothing is captured).
    pub env: Value,
    pub meta: *const FuncMeta,
    /// Current source line, updated by compiled code before calls.
    pub line: u32,
    pub flags: u32,
    /// Runtime scratch: `$~` / `$_` frame-local specials, lazily allocated.
    pub specials: Value,
}
pub const FRAME_SIZE: usize = core::mem::size_of::<Frame>();
pub const FRAME_PREV_OFFSET: usize = 0;
pub const FRAME_SELF_OFFSET: usize = 8;
pub const FRAME_DATA_OFFSET: usize = 16;
pub const FRAME_BLK_OFFSET: usize = 24;
pub const FRAME_ENV_OFFSET: usize = 32;
pub const FRAME_META_OFFSET: usize = 40;
pub const FRAME_LINE_OFFSET: usize = 48;
pub const FRAME_FLAGS_OFFSET: usize = 52;
pub const FRAME_SPECIALS_OFFSET: usize = 56;

const _: () = assert!(FRAME_SIZE == 64);
