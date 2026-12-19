//! Runtime entry points callable from compiled code.
//!
//! This table is the single source of truth: `jdruby-codegen` declares exactly
//! these symbols in every LLVM module, and `jdruby-runtime` defines each one as
//! `#[no_mangle] pub unsafe extern "C" fn` and registers its address for the
//! JIT. A runtime test asserts that every name here resolves.
//!
//! Conventions
//! * `V` = `Value` (i64), `P` = pointer, `I` = i64 integer, `F` = f64.
//! * `th` is `*mut ThreadHead`, `fr` is the `*mut Frame` of the caller.
//! * `name` arguments are Symbol values.
//! * Any function returning `V` returns `UNDEF` when an exception is pending.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    V,
    P,
    I,
    F,
    Void,
}

#[derive(Clone, Copy, Debug)]
pub struct RtFn {
    pub name: &'static str,
    pub params: &'static [Ty],
    pub ret: Ty,
}

macro_rules! rt_fns {
    ($( $(#[$doc:meta])* $name:ident ( $($p:ident),* ) -> $ret:ident ; )*) => {
        pub const RT_FNS: &[RtFn] = &[
            $( RtFn { name: stringify!($name), params: &[$(Ty::$p),*], ret: Ty::$ret }, )*
        ];
    };
}

rt_fns! {
    // ---- module setup ------------------------------------------------------
    /// (ptr, len) -> Symbol value. Called from module init for every symbol.
    jd_rt_intern(P, I) -> V;
    /// (ptr, len, encoding_ptr, encoding_len) for non-UTF-8 identifiers.
    jd_rt_intern_encoded(P, I, P, I) -> V;

    // ---- calls -------------------------------------------------------------
    /// (th, recv, name, argc, argv, blk, flags, cache: *mut CallCache)
    jd_rt_send(P, V, V, I, P, V, I, P) -> V;
    /// (th, fr, argc, argv, blk, flags) — `super`; `CALL_ZSUPER` re-reads args.
    jd_rt_super(P, P, I, P, V, I) -> V;
    /// cpx2: `jd_rt_super` with a per-site cache (tier 2; call.rs `super_site`).
    jd_rt_super_cc(P, P, I, P, V, I, P) -> V;
    /// (th, fr, argc, argv, flags) — `yield` to the block of the home method.
    jd_rt_yield(P, P, I, P, I) -> V;
    /// (th, proc) after a direct call of a block body returned UNDEF (cpx2
    /// direct yield): the value of a `break`/`return`/`next` aimed at this
    /// proc (pending throw cleared), else UNDEF (the exception propagates).
    jd_rt_yield_ret(P, V) -> V;
    /// (th, fr, code: JdFn, meta: *const FuncMeta, env, is_lambda) -> Proc.
    /// Block literal / `->(){}`; captures self, cref and the home frame.
    jd_rt_make_proc(P, P, P, P, V, I) -> V;
    /// (th, fr, meta, argc, argv, locals: *mut Value) -> nil | UNDEF.
    /// General argument binding (optionals, rest, post, keywords, block
    /// auto-splat) into the first local slots; raises ArgumentError.
    /// Optional params without a supplied value are left as UNDEF so the
    /// compiled prologue can evaluate their default expressions.
    jd_rt_bind_args(P, P, P, I, P, P) -> V;
    /// (th, fr, argc, expected) -> UNDEF. Raises the arity ArgumentError.
    jd_rt_arity_error(P, P, I, I) -> V;
    /// (th) -> nil | UNDEF. Safepoint slow path when `interrupt != 0`.
    jd_rt_poll(P) -> V;

    // ---- environments (captured locals) ------------------------------------
    /// (th, parent_env, nslots) -> Env with every slot nil.
    jd_rt_env_new(P, V, I) -> V;
    /// yj7 (th, buf, parent_env, nslots) -> Env in `buf` (a frame alloca of
    /// ENV_SLOTS_OFFSET/8 + nslots + 1 words) or on the heap (switch off).
    jd_rt_env_frame(P, P, V, I) -> V;

    // ---- variables ---------------------------------------------------------
    /// (th, self, name, cache: *mut SlotCache)
    jd_rt_ivar_get(P, V, V, P) -> V;
    /// (th, self, name, val, cache) — raises FrozenError.
    jd_rt_ivar_set(P, V, V, V, P) -> V;
    jd_rt_gvar_get(P, V) -> V;
    jd_rt_gvar_set(P, V, V) -> V;
    /// (th, fr, name)
    jd_rt_cvar_get(P, P, V) -> V;
    jd_rt_cvar_set(P, P, V, V) -> V;
    /// (th, fr, name, cache) — lexical-scope constant lookup with autoload.
    jd_rt_const_get(P, P, V, P) -> V;
    /// (th, base, name) — `base::Name`.
    jd_rt_const_get_from(P, V, V) -> V;
    /// (th, name) — `::Name`.
    jd_rt_const_get_top(P, V) -> V;
    /// (th, fr, base | UNDEF for lexical, name, val)
    jd_rt_const_set(P, P, V, V, V) -> V;
    /// (th, fr, kind, n) — `$~`-derived specials: kind 0 = `$~`, 1 = `$N`
    /// (n = group), 2 = `$&`, 3 = `` $` ``, 4 = `$'`, 5 = `$+`, 6 = `$_`.
    jd_rt_special_get(P, P, I, I) -> V;
    /// (th, fr, kind, val) — sets `$~` (kind 0) or `$_` (kind 6).
    jd_rt_special_set(P, P, I, V) -> V;

    // ---- definitions -------------------------------------------------------
    /// (th, fr, name, code, meta) -> Symbol. `def name` in the current cref
    /// with the current default visibility.
    jd_rt_def_method(P, P, V, P, P) -> V;
    /// (th, fr, recv, name, code, meta) -> Symbol. `def recv.name`.
    jd_rt_def_smethod(P, P, V, V, P, P) -> V;
    /// (th, fr, base | UNDEF, name, superclass | UNDEF) -> Class (opened or
    /// created; raises TypeError on superclass mismatch).
    jd_rt_def_class(P, P, V, V, V) -> V;
    /// (th, fr, base | UNDEF, name) -> Module.
    jd_rt_def_module(P, P, V, V) -> V;
    /// (th, obj) -> singleton class (`class << obj`).
    jd_rt_singleton_class(P, V) -> V;
    /// (th, fr, module, code, meta) -> body result. Runs a class/module body
    /// with self = module and a new cref.
    jd_rt_exec_body(P, P, V, P, P) -> V;
    /// (th, fr, new_name, old_name)
    jd_rt_alias(P, P, V, V) -> V;
    jd_rt_gvar_alias(P, V, V) -> V;
    /// (th, fr, name)
    jd_rt_undef(P, P, V) -> V;

    // ---- literals ----------------------------------------------------------
    /// (th, ptr, len, flags) -> String. flags bit 0: binary (ASCII-8BIT),
    /// bit 1: frozen literal, bit 2: US-ASCII.
    jd_rt_str_new(P, P, I, I) -> V;
    /// (th, argc, argv) -> String. Interpolation: each part gets `to_s`.
    jd_rt_str_concat(P, I, P) -> V;
    /// (th, str) -> Symbol (dynamic symbol literal `:"a#{b}"`).
    jd_rt_str_to_sym(P, V) -> V;
    /// (th, f64) -> Float that did not fit a flonum.
    jd_rt_float_new(P, F) -> V;
    /// (th, ptr, len, radix) -> Integer (literal too large for a fixnum).
    jd_rt_int_from_str(P, P, I, I) -> V;
    jd_rt_array_new(P, I, P) -> V;
    /// (th, v) -> Array. Splat coercion (`*v`): to_a, or `[v]`.
    jd_rt_splat(P, V) -> V;
    /// (th, ary, v) -> ary. Appends one element (building splat arg lists).
    jd_rt_array_push(P, V, V) -> V;
    /// (th, ary, other) -> ary. Appends all elements of `other` (an Array).
    jd_rt_array_concat(P, V, V) -> V;
    /// (th, argc, argv) -> Hash from alternating key, value words.
    jd_rt_hash_new(P, I, P) -> V;
    /// (th, hash, other) -> hash. `**other` merge (to_hash coercion).
    jd_rt_hash_merge(P, V, V) -> V;
    /// (th, lo, hi, exclusive)
    jd_rt_range_new(P, V, V, I) -> V;
    /// (th, source: String, options) -> Regexp.
    jd_rt_regexp_new(P, V, I) -> V;
    /// (th, source, options with jdruby_ir::RE_STATIC) -> the shared frozen
    /// Regexp of a constant literal (cg23, runtime assume.rs).
    jd_rt_regexp_lit(P, V, I) -> V;
    /// (th, site) -> cached Regexp, nil (owner), false (recursive) or UNDEF.
    jd_rt_regexp_once_enter(P, I) -> V;
    /// (th, site, entry result, Regexp or nil on unwind).
    jd_rt_regexp_once_finish(P, I, V, V) -> Void;
    /// (th, fr) -> Proc | nil. The block of the current method as an object
    /// (`&blk` parameter, `block_given?`, `proc {}` without block).
    jd_rt_block_proc(P, P) -> V;

    // ---- exceptions and non-local exits ------------------------------------
    /// (th, exc) -> UNDEF. Makes `exc` pending (fills the backtrace once).
    jd_rt_raise(P, V) -> V;
    /// (th) -> pending exception, clearing it and setting `$!`. If the
    /// pending object is a non-local exit (not an exception) it stays pending
    /// and UNDEF is returned, so handlers re-propagate it.
    jd_rt_exc_take(P) -> V;
    /// (th, exc, matcher) -> true | false | UNDEF. `matcher === exc`, where
    /// matcher may be an Array from a splat in a rescue list.
    jd_rt_exc_match(P, V, V) -> V;
    /// (th, exc | nil) — restores `$!` when a rescue body finishes.
    jd_rt_errinfo_set(P, V) -> V;
    /// (th, fr, kind: THROW_*, val) -> UNDEF. Starts a non-local exit from a
    /// block: break/return target the home frame of the proc.
    jd_rt_throw(P, P, I, V) -> V;
    /// (th, fr, kind) -> value | UNDEF. Called when a call made by `fr`
    /// returned UNDEF: if the pending object is a `kind` exit aimed at this
    /// frame, clears it and returns its value; otherwise UNDEF (propagate).
    jd_rt_catch(P, P, I) -> V;
    /// (th) -> true | false. Is something other than a StandardError-style
    /// exception pending (so `ensure` must re-propagate after running)?
    jd_rt_pending_save(P) -> V;
    /// (th, saved) -> UNDEF | nil. Re-installs what `jd_rt_pending_save`
    /// took out before an `ensure` body ran.
    jd_rt_pending_restore(P, V) -> V;

    // ---- reflection-ish syntax ---------------------------------------------
    /// (th, fr, kind: DEFINED_*, a, b) -> String | nil.
    jd_rt_defined(P, P, I, V, V) -> V;
    /// (th) -> *const u32. Bitmask of redefined core operators (see
    /// `REDEF_*`); compiled fast paths test it before inlining arithmetic.
    jd_rt_redef_flags(P) -> P;

    // ---- arithmetic slow paths ---------------------------------------------
    /// Integer overflow / mixed-type fallbacks for inlined operators. They do
    /// full dispatch when the fast path does not apply.
    jd_rt_op_add(P, V, V) -> V;
    jd_rt_op_sub(P, V, V) -> V;
    jd_rt_op_mul(P, V, V) -> V;
    jd_rt_op_div(P, V, V) -> V;
    jd_rt_op_mod(P, V, V) -> V;
    jd_rt_op_lt(P, V, V) -> V;
    jd_rt_op_le(P, V, V) -> V;
    jd_rt_op_gt(P, V, V) -> V;
    jd_rt_op_ge(P, V, V) -> V;
    jd_rt_op_eq(P, V, V) -> V;
    jd_rt_op_neq(P, V, V) -> V;
    jd_rt_op_aref(P, V, V) -> V;
    jd_rt_op_aset(P, V, V, V) -> V;
    jd_rt_op_lshift(P, V, V) -> V;
    jd_rt_op_not(P, V) -> V;

    // ---- added by codegen (worker cg) --------------------------------------
    /// (th, ptr, len) -> UNDEF. Raises NotImplementedError with the given
    /// UTF-8 message; emitted for IR instructions the back end does not know.
    jd_rt_not_implemented(P, P, I) -> V;
    /// (obj: *mut Header, new) — GC write barrier after compiled code stored
    /// the heap Value `new` into a field of `obj` (inline env slot stores).
    /// Compiled code only calls it when `new` is a heap pointer.
    jd_rt_write_barrier(P, V) -> Void;
    /// (obj, slot: *mut Value, new) — slot-aware barrier after compiled code
    /// stored heap Value `new` into element slot `slot` of `obj` (Array
    /// element storage): card-marks the slot instead of remembering `obj`.
    jd_rt_write_barrier_slot(P, P, V) -> Void;
    /// (th, cls, cache: *mut [u64; 2]) -> fresh plain object of `cls` (no
    /// initialize; same as `jd_rt_obj_new`). Fills `cache = [cls, inline
    /// slot count]` once the class knows its ivars, for the inline
    /// allocation fast path (`@jd_alloc_obj`, see meta.rs THREAD_TLAB_OFFSET).
    /// Never raises.
    jd_rt_obj_new_c(P, V, P) -> V;
    /// (th, ignored) -> *const u64. Stable pointer to the global method
    /// serial (compared with `CallCache.words[1]` on direct calls). Codegen
    /// calls it once at module init with th = NULL.
    jd_rt_method_serial(P) -> P;
    /// (th, ignored) -> *const [u64; CORE_CLASS_COUNT]: classes of the
    /// immediates and of the core containers (indices `CC_*`), fixed after
    /// boot. Called once at module init. Provided by the driver
    /// (`jdruby_aot::jd_rt_core_classes`).
    jd_rt_core_classes(P) -> P;
    /// (th, ignored) -> *const u64. Stable pointer to the global constant
    /// serial: compiled code answers a lexical constant from its SlotCache
    /// (words [serial, value]) when words[0] equals it and words[1] != 0,
    /// else calls `jd_rt_const_get` (which fills the cache). Called once at
    /// module init. Provided by the driver (`jdruby_aot::jd_rt_const_serial`).
    jd_rt_const_serial(P) -> P;

    // ---- yj4/yj5 frame-allocated block literals (JDRUBY_STACK_PROC=1) -------
    /// (th, fr, code, meta, env, slot: *mut [u8; STACK_PROC_SLOT]) -> Proc
    /// built in the caller's frame slot (FL_STACK); valid until the call
    /// it is passed to returns. Never raises.
    jd_rt_stack_proc_make(P, P, P, P, V, P) -> V;
    /// (blk) — end of the call a stack proc was made for (CHECK mode).
    jd_rt_stack_proc_exit(V) -> Void;
    /// (me, blk) -> blk, or its heap copy unless method entry `me` may
    /// receive a frame block (call.rs `blk_ok`). Never raises.
    jd_rt_blk_pass(V, V) -> V;
}

/// Bytes of the frame slot compiled code reserves per stack-proc literal
/// (>= size_of RProc, checked by the runtime).
pub const STACK_PROC_SLOT: usize = 256;

/// Indices into the `jd_rt_core_classes` table.
pub const CC_INTEGER: usize = 0;
pub const CC_FLOAT: usize = 1;
pub const CC_NIL: usize = 2;
pub const CC_TRUE: usize = 3;
pub const CC_FALSE: usize = 4;
pub const CC_SYMBOL: usize = 5;
pub const CC_ARRAY: usize = 6;
pub const CC_HASH: usize = 7;
pub const CC_STRING: usize = 8;
pub const CORE_CLASS_COUNT: usize = 9;

// Bits of the word behind `jd_rt_redef_flags`: set once a core operator method
// is redefined on that class, which disables the matching inlined fast path.
pub const REDEF_INT_ARITH: u32 = 1; // Integer#+ - * / %
pub const REDEF_INT_CMP: u32 = 2; // Integer#< <= > >= == !=
pub const REDEF_FLOAT_ARITH: u32 = 4;
pub const REDEF_FLOAT_CMP: u32 = 8;
pub const REDEF_ARRAY_INDEX: u32 = 16; // Array#[] []= <<
pub const REDEF_HASH_INDEX: u32 = 32;
pub const REDEF_NOT: u32 = 64; // BasicObject#!
pub const REDEF_STRING: u32 = 128;
/// Some core iterator name (`each`, `map`, `times`... jdruby-opt
/// `envdemote::NO_SPILL`) got a user definition: env-demoted code spills
/// binding-only locals around literal-block sends to those names.
pub const REDEF_CORE_ITER: u32 = 256;
/// cpx4: Symbol#== (runtime `jd_rt_op_eq` Symbol fast path).
pub const REDEF_SYMBOL_EQ: u32 = 512;

/// Entry points provided by the CLI/AOT driver (crates/jdruby `aot.rs`), not
/// by the runtime crate (so `RT_FNS` and the runtime's `rt_symbols()` stay in
/// sync). Used by inlined code (jdruby-opt inline.rs); cg4.
pub const DRIVER_FNS: &[RtFn] = &[
    // The eager JIT checks this process-wide event mask before entering
    // Ruby code. An observed invocation runs with the original HIR.
    // Init also publishes the unit's stable FuncMeta table. A lazy
    // submodule uses its parent's table and passes (null, 0).
    RtFn { name: "jd_interp_trace_mask", params: &[Ty::P, Ty::I], ret: Ty::P },
    // (th, self, argc, argv, blk, data, compiled meta, function index)
    RtFn { name: "jd_interp_trace_enter", params: &[Ty::P, Ty::V, Ty::I, Ty::P, Ty::V, Ty::V, Ty::P, Ty::I], ret: Ty::V },
    // Already running when a hook was enabled: (th, frame, event, value,
    // function index, spilled locals, register count, saved binding).
    RtFn { name: "jd_interp_trace_event", params: &[Ty::P, Ty::P, Ty::I, Ty::V, Ty::I, Ty::P, Ty::I, Ty::P], ret: Ty::V },
    // (th, recv, name sym, key, kind | fcall << 8, cache) -> method entry or
    // false. kind 0: compiled method whose `RMe.meta == key`; 2/3: attr
    // reader/writer of ivar `key`; `| 0x200`: `recv` is already the class
    // (scalar-replaced receiver). Fills `cache = [class_of(recv), method
    // serial, result]`. Never raises.
    RtFn { name: "jd_rt_inline_check", params: &[Ty::P, Ty::V, Ty::V, Ty::I, Ty::I, Ty::P], ret: Ty::V },
    // (th, cls, init meta, cache) -> `initialize` method entry when `cls` is a
    // non-singleton class with the plain-object allocator, `cls.new` is the
    // builtin `Class#new` and `initialize` has meta `init`; else false.
    // Fills `cache = [cls, method serial, result]`. Never raises.
    RtFn { name: "jd_rt_new_check", params: &[Ty::P, Ty::V, Ty::P, Ty::P], ret: Ty::V },
    // (th, cls) -> fresh plain object of `cls` (no initialize). Never raises.
    RtFn { name: "jd_rt_obj_new", params: &[Ty::P, Ty::V], ret: Ty::V },
    // (unit invalid word, method name sym): registers the compiled unit as
    // depending on the resolution of that name (jdruby-runtime assume.rs).
    RtFn { name: "jd_rt_assume_dep", params: &[Ty::P, Ty::V], ret: Ty::Void },
    // (method name sym) -> `[broken: u64, _]`: while `broken` is 0 the name
    // has exactly one definition in the system (jdruby-runtime assume.rs;
    // cg14 self-recursive direct calls pass their own `data`).
    RtFn { name: "jd_rt_name_word", params: &[Ty::V], ret: Ty::P },
];

/// Every entry point compiled code may call.
pub fn all_fns() -> impl Iterator<Item = &'static RtFn> {
    RT_FNS.iter().chain(DRIVER_FNS.iter())
}
