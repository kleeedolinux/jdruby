//! Static metadata the compiler emits next to each function, and the flag
//! words passed to runtime entry points.

/// Byte string emitted as a constant by the compiler.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StrRef {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FuncKind {
    Top = 0,
    Method = 1,
    Block = 2,
    Lambda = 3,
    ClassBody = 4,
    Eval = 5,
}

/// Parameter list of a method/block. Parameters occupy the first local slots
/// in this order: required, optional, rest, post-required, keywords, kwrest,
/// block. `-1` means "absent" for the `i32` slot fields.
#[repr(C)]
pub struct ParamSpec {
    pub req: u32,
    pub opt: u32,
    pub post: u32,
    pub rest_slot: i32,
    /// Keyword names as symbol values (interned by module init).
    pub kw_names: *const u64,
    pub kw_count: u32,
    /// The first `kw_required` keywords have no default.
    pub kw_required: u32,
    pub kwrest_slot: i32,
    pub block_slot: i32,
    pub flags: u32,
}
/// `**nil`
pub const PARAM_NO_KWARGS: u32 = 1;
/// `...` forwarding
pub const PARAM_FORWARD_ALL: u32 = 2;
/// Block with more than one declared parameter: a single Array argument is
/// spread across the parameters.
pub const PARAM_BLOCK_AUTOSPLAT: u32 = 4;
/// Only required positionals: the callee prologue copies argv itself.
pub const PARAM_SIMPLE: u32 = 8;

#[repr(C)]
pub struct FuncMeta {
    pub name: StrRef,
    /// cg31: the source file, one `StrRef` shared by every function of a
    /// file (null: unknown). 8 B instead of 16 per function.
    pub file: *const StrRef,
    pub line: u32,
    pub kind: FuncKind,
    pub params: ParamSpec,
    /// Number of heap-environment slots this function allocates (0 = no env).
    /// (cg31: next to `flags`, so the struct has no padding: 112 B.)
    pub env_slots: u32,
    pub flags: u32,
    /// Names of env slots (symbol values), for `binding`/`local_variables`.
    /// A closure can also have a capture table after these `env_slots`
    /// words, including when it owns no slots. An optional table of
    /// assignment counts follows it. See `FUNC_OUTER_VARS`, `FUNC_ENV_WRITES`.
    pub env_names: *const u64,
    /// Parameter names as symbol values, one per parameter slot in
    /// `ParamSpec` order (req, opt, rest, post, kw, kwrest, block); anonymous
    /// parameters use `*`, `**`, `&`. Null when the compiler did not record
    /// them. Used by `Method#parameters` / `Proc#parameters`.
    pub param_names: *const u64,
    /// Nearest lexical environment owner or eval root. Each eval root
    /// links to its binding's lexical scope at module initialization.
    /// Skip zero-slot entries when walking the heap environment chain.
    /// Null for top-level, method and class bodies.
    pub parent: *const FuncMeta,
}
/// Function calls `binding`/`eval`-like methods: all locals live in the env.
pub const FUNC_FULL_ENV: u32 = 1;
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<FuncMeta>() == 112, "FuncMeta layout (cg31): emit.rs %FuncMeta must match");
/// yj5: the method's `&blk` parameter does not escape (jdruby-ir blkesc.rs):
/// a frame-allocated block may be bound to it (runtime call.rs `blk_ok`).
pub const FUNC_BLK_NOESCAPE: u32 = 2;
/// yj6: the method's `&blk` parameter has an env slot (same name in
/// `env_names`, kept for Proc#binding) that compiled code never reads or
/// writes; it starts nil and the runtime fills it from `Frame.blk` when a
/// heap Proc of the activation is made (jdruby-runtime call.rs
/// `blk_env_fill`). jdruby-ir blkesc.rs `blk_lazy_env`.
pub const FUNC_BLK_LAZY_ENV: u32 = 4;
/// A method with no block parameter, yield, super or argument forwarding.
pub const FUNC_IGNORES_BLOCK: u32 = 8;
/// The source unit was compiled by eval. Its filename is a display name,
/// even if a real file with that name had already been loaded.
pub const FUNC_EVAL_SOURCE: u32 = 16;
/// The tail of `env_names` contains a count and one word per outer
/// variable, in lexical order. It belongs to this block even when another
/// block on its source line has the same parameter and environment layout.
pub const FUNC_OUTER_VARS: u32 = 32;
/// Two bits per owned slot after the names and optional capture table.
/// A later eval must know if an outer local may have been reassigned.
/// Omitted for functions whose locals are all assigned exactly once.
pub const FUNC_ENV_WRITES: u32 = 64;
pub const ENV_WRITES_PER_WORD: usize = 32;

/// The interpreter and LLVM emit the same packed assignment counts.
pub fn env_write_words(counts: &[u8], slots: usize) -> impl ExactSizeIterator<Item = u64> + '_ {
    assert!(counts.is_empty() || counts.len() == slots);
    counts.chunks(ENV_WRITES_PER_WORD).map(|chunk| {
        chunk.iter().enumerate().fold(0u64, |word, (i, &n)| word | ((n.min(2) as u64) << (2 * i)))
    })
}

pub const fn decode_env_write(word: u64, slot: usize) -> u8 {
    ((word >> (2 * (slot % ENV_WRITES_PER_WORD))) & 3) as u8
}

#[test]
fn env_writes_roundtrip() {
    let counts: [u8; 67] = core::array::from_fn(|i| (i % 4) as u8);
    let mut words = env_write_words(&counts, counts.len());
    assert_eq!(words.len(), 3);
    let mut word = 0;
    for (slot, &count) in counts.iter().enumerate() {
        if slot % ENV_WRITES_PER_WORD == 0 {
            word = words.next().unwrap();
        }
        assert_eq!(decode_env_write(word, slot), count.min(2));
    }
    assert_eq!(env_write_words(&[], 21).len(), 0);
}

/// A static symbol's low byte is 0x0c. Use bits 4..6 of the metadata
/// word for a write by the closure and the owner's assignment count
/// (saturated at two). This word is never passed to Ruby as a Value.
pub const fn outer_var_flags(write: bool, assignments: u8) -> u64 {
    let count = if assignments > 2 { 2 } else { assignments };
    ((write as u64) << 4) | ((count as u64) << 5)
}

/// Recover a named capture's symbol, write flag and assignment count.
pub const fn decode_outer_var(word: u64) -> (crate::Value, bool, u8) {
    (crate::Value(word & !0x70), word & 0x10 != 0, ((word >> 5) & 3) as u8)
}

#[test]
fn outer_var_roundtrip() {
    for id in [0, 1, u64::MAX >> crate::SYMBOL_SHIFT] {
        let name = crate::Value::static_sym(id);
        for write in [false, true] {
            for count in [0, 1, 2, u8::MAX] {
                let word = name.0 | outer_var_flags(write, count);
                assert_eq!(decode_outer_var(word), (name, write, count.min(2)));
            }
        }
    }
}

// Statics holding raw pointers to other immutable statics.
unsafe impl Sync for FuncMeta {}
unsafe impl Sync for StrRef {}
unsafe impl Sync for ParamSpec {}

/// Per call-site inline cache. Zero-initialised by the compiler, filled by the
/// runtime's dispatch:
/// `words = [class_of(recv) bits, method serial at fill, method entry, func]`.
/// `func` is always a valid `JdFn` for a filled entry (compiled code, or the
/// builtin trampoline which checks arity and pushes a frame); protected
/// methods are never cached. Compiled code may call `func(th, recv, argc,
/// argv, blk, me)` directly when: the site has no SPLAT/KWARGS/BLOCK_PASS,
/// recv is a heap object whose header class equals `words[0]`, `words[1]`
/// equals `*jd_rt_method_serial()`, and the native stack pointer is at or
/// above the thread's stack limit (`THREAD_STACK_LIMIT_OFFSET`). Before the
/// call it must clear the thread's kwargs byte (`THREAD_KW_OFFSET`).
#[repr(C)]
pub struct CallCache {
    pub words: [u64; 4],
}
/// Per-site cache for constants and instance variables. For ivars:
/// `words = [key, index + 1]` where key = header class for `Kind::Object`
/// receivers (other kinds use `class | 1`, so inline checks miss). A plain
/// object has `flags >> 32` inline slots at `OBJ_SLOTS_OFFSET`; a slot
/// holding `UNDEF` reads as nil.
#[repr(C)]
pub struct SlotCache {
    pub words: [u64; 2],
}

/// Byte offsets into the runtime `Thread` (which starts with `ThreadHead`)
/// that compiled code may touch on the direct-call path (runtime-defined).
pub const THREAD_KW_OFFSET: usize = 24;
/// `usize` stack limit: when `sp < limit`, take the slow path (it raises
/// SystemStackError).
pub const THREAD_STACK_LIMIT_OFFSET: usize = 32;
/// `*mut u64`: the calling OS thread's JDGC TLAB (null = always take the slow
/// path). Inline allocation in compiled code (jdruby-gc `alloc` fast path):
/// `cur = tlab[0]; end = cur + size; if end > tlab[1] -> slow path`; else
/// `tlab[0] = end; tlab[2] += 1`, set the object's start bit (block =
/// `cur & !(GC_BLOCK_SIZE - 1)`, granule `g = (cur - block) >> 3`, bit `g` of
/// the bitmap at `block + GC_OFF_START_BM`), store `flags` (kind | sub-kind
/// bits, no GC bits) at +0 and the class at +8. The memory is already zero.
/// Only for kinds without a kind finalizer and `16 <= size < GC_INLINE_MAX`,
/// size a multiple of 8. Kind-specific fields are initialised by the caller
/// as the runtime constructor would (plain objects: `UNDEF` slots, cap in
/// `flags >> 32`).
pub const THREAD_TLAB_OFFSET: usize = 40;
pub const TLAB_CURSOR_OFFSET: usize = 0;
pub const TLAB_LIMIT_OFFSET: usize = 8;
pub const TLAB_COUNT_OFFSET: usize = 16;
pub const GC_BLOCK_SIZE: usize = 32 * 1024;
pub const GC_OFF_START_BM: usize = 256;
pub const GC_INLINE_MAX: usize = 8 * 1024;
/// First inline instance-variable slot of a `Kind::Object`.
pub const OBJ_SLOTS_OFFSET: usize = 24;
/// Method entry (runtime `RMe`, `repr(C)`) fields compiled code reads to
/// inline attribute accessors found in a CallCache: `kind` byte and the
/// accessor's ivar SlotCache (`ic = [key, index + 1]`, same rules as
/// `SlotCache`). Runtime owns the layout; keep in sync with `obj.rs::RMe`.
pub const ME_KIND_OFFSET: usize = OBJ_BASE_SIZE + 25;
pub const ME_IC_OFFSET: usize = OBJ_BASE_SIZE + 72;
pub const ME_OWNER_OFFSET: usize = OBJ_BASE_SIZE;
pub const ME_ORIG_NAME_OFFSET: usize = OBJ_BASE_SIZE + 16;
/// `RMe.meta` (`*const FuncMeta` of a compiled method; inlining guards compare
/// it, see jdruby-opt inline.rs). Runtime test `rme_meta_offset` checks it.
pub const ME_META_OFFSET: usize = OBJ_BASE_SIZE + 48;
/// `RMe.func` (current code of the entry; tier promotion swaps it).
pub const ME_FUNC_OFFSET: usize = OBJ_BASE_SIZE + 32;
/// Size of the common base of runtime objects other than Object/Exception/
/// Class/Env/buffers (runtime obj.rs `RBasic`): the 16-byte header plus
/// padding. Every offset below follows from it; the runtime asserts them
/// and compiled code (emit.rs, baseline.rs) must use these constants.
/// (16 = no padding, since obj1's flip, chat 24476; it was 24 with the old
/// per-object ivars word.)
pub const OBJ_BASE_SIZE: usize = 16;
/// Array/String storage (runtime buf.rs `GcVec`, right after the base):
/// element pointer, `u32` length, `u32` capacity, then the inline
/// elements. `ptr == obj + ARY_INLINE_OFFSET` <=> inline.
pub const ARY_PTR_OFFSET: usize = OBJ_BASE_SIZE;
pub const ARY_LEN_OFFSET: usize = OBJ_BASE_SIZE + 8;
pub const ARY_CAP_OFFSET: usize = OBJ_BASE_SIZE + 12;
pub const ARY_INLINE_OFFSET: usize = OBJ_BASE_SIZE + 16;
/// Proc (runtime `RProc`): captured env and self.
pub const PROC_ENV_OFFSET: usize = OBJ_BASE_SIZE;
pub const PROC_SELF_OFFSET: usize = OBJ_BASE_SIZE + 8;
/// cpx2 direct yield (emit.rs Inst::Yield): code pointer (null for native procs),
/// block of the home method, native function (null for compiled bodies).
pub const PROC_CODE_OFFSET: usize = OBJ_BASE_SIZE + 16;
pub const PROC_OUTER_BLK_OFFSET: usize = OBJ_BASE_SIZE + 56;
pub const PROC_NATIVE_OFFSET: usize = OBJ_BASE_SIZE + 88;
// (AOT objects and the precompiled library are keyed by the jdruby
// executable's identity, driver.rs `exe_id`, so a layout change needs no
// extra version check.)
pub const ME_KIND_ATTR_READER: u8 = 2;
pub const ME_KIND_ATTR_WRITER: u8 = 3;

// ---- call flags (`jd_rt_send` and friends) --------------------------------
/// Receiver is implicit self: private methods are callable.
pub const CALL_FCALL: u64 = 1;
/// Bare identifier that could be a local variable (`foo`): NameError wording.
pub const CALL_VCALL: u64 = 2;
/// Arguments were packed: `argc == 1` and `argv[0]` is an Array to spread.
pub const CALL_SPLAT: u64 = 4;
/// Last argument is a Hash carrying keyword arguments.
pub const CALL_KWARGS: u64 = 8;
/// `blk` came from `&expr` and still needs `to_proc`.
pub const CALL_BLOCK_PASS: u64 = 16;
/// `super` with no argument list (runtime re-reads the params of the caller).
pub const CALL_ZSUPER: u64 = 32;
/// Attribute/index assignment (`a.b = v`, `a[i] = v`): result is discarded.
pub const CALL_ASSIGN: u64 = 64;
/// al3: with `CALL_SPLAT`: `argv` = [lead args.., splat operand, keywords..];
/// the lead count is `(flags >> CALL_LEAD_SHIFT) & 0xff` (IR `CallFlags::lead`).
pub const CALL_SPLAT_LEAD: u64 = 128;
pub const CALL_LEAD_SHIFT: u64 = 8;

// ---- non-local exits (`jd_rt_throw`) --------------------------------------
pub const THROW_BREAK: u64 = 1;
pub const THROW_RETURN: u64 = 2;
pub const THROW_NEXT: u64 = 3;
pub const THROW_RETRY: u64 = 4;
pub const THROW_REDO: u64 = 5;

// ---- `defined?` kinds (`jd_rt_defined`) -----------------------------------
pub const DEFINED_IVAR: u64 = 1;
pub const DEFINED_GVAR: u64 = 2;
pub const DEFINED_CVAR: u64 = 3;
pub const DEFINED_CONST: u64 = 4;
pub const DEFINED_METHOD: u64 = 5;
pub const DEFINED_YIELD: u64 = 6;
pub const DEFINED_ZSUPER: u64 = 7;
pub const DEFINED_CONST_FROM: u64 = 8;
pub const DEFINED_FUNC: u64 = 9;
