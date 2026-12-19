//! Heap object layouts, allocation through JDGC, GC hooks and typed access.
//!
//! Every runtime-defined object starts with [`RBasic`]: the 16-byte ABI
//! `Header` followed by a pointer to the instance-variable vector (indexes come
//! from the per-class ivar index table, see `class::ivar_*`).
use crate::class::{ClassData, RClass};
use crate::hash::HashData;
use crate::*;
use jdruby_gc::Visitor;
pub use crate::buf::{AryVec, StrBuf};
use crate::buf::owner_size;
use num_bigint::BigInt;
use std::any::Any;

/// The common base: the 16-byte ABI header (CRuby's RBasic). Only
/// plain Objects, Exceptions and classes carry an ivar word ([`RObject`],
/// `RClass`); ivars of every other kind live in a side table keyed by
/// address (`FL_EXIVAR` set, such objects never move: see `exivar_*`).
/// `BASE_PAD` words of padding keep the old 24-byte base until compiled
/// code (emit.rs, baseline.rs) reads the jdruby-abi offsets; the base size
/// is `jdruby_abi::ARY_PTR_OFFSET` (16 = no padding).
#[repr(C)]
pub struct RBasic {
    pub h: Header,
    _pad: [u64; BASE_PAD],
}
pub const BASE_PAD: usize = (jdruby_abi::OBJ_BASE_SIZE - 16) / 8;
const _: () = assert!(std::mem::size_of::<RBasic>() == jdruby_abi::OBJ_BASE_SIZE);
/// Spill buffer for ivars beyond the inline slots.
#[repr(C)]
pub struct RIvBuf {
    pub h: Header,
    pub len: u64,
    // followed by `len` Values
}
pub const IVBUF_SLOTS_OFFSET: usize = 24;
#[inline(always)]
pub fn ivbuf_slots(b: Value) -> *mut Value {
    unsafe { (b.as_ptr() as *mut u8).add(IVBUF_SLOTS_OFFSET) as *mut Value }
}
#[inline(always)]
pub fn ivbuf_len(b: Value) -> usize {
    unsafe { (*(b.as_ptr() as *mut RIvBuf)).len as usize }
}
/// New spill buffer of `len` slots copying `old` (UNDEF-filled).
pub fn ivbuf_grow(old: Value, len: usize) -> Value {
    let v = alloc_raw(IVBUF_SLOTS_OFFSET + 8 * len, Kind::Internal, Value::FALSE);
    set_kbits(v, INT_IVBUF);
    unsafe { (*(v.as_ptr() as *mut RIvBuf)).len = len as u64 };
    let p = ivbuf_slots(v);
    let n = if old.is_heap() { ivbuf_len(old).min(len) } else { 0 };
    for i in 0..len {
        unsafe { *p.add(i) = if i < n { *ivbuf_slots(old).add(i) } else { Value::UNDEF } };
    }
    v
}
/// Plain Object (`Kind::Object`, inline slots follow at `OBJ_SLOTS_OFFSET`)
/// and Exception (no inline slots).
#[repr(C)]
pub struct RObject {
    pub h: Header,
    /// Spill ivar buffer: a GC object (`Kind::Internal`/`INT_IVBUF`), or a
    /// non-heap value (0 = false after allocation) when there is none. Being
    /// on the GC heap, it needs no finalizer.
    pub ivars: Value,
}
pub const OBJ_IVARS_OFFSET: usize = 16;
const _: () = assert!(std::mem::offset_of!(RObject, ivars) == OBJ_IVARS_OFFSET);

// ---- generic ivars (side table) ----------------------------------------------
/// Spill buffers of objects without an ivar word, keyed by object address.
/// Entries are traced from their owner (`tr_basic`) and dropped by a weak
/// callback when the owner dies; owners carry `FL_EXIVAR`, so JDGC never
/// moves them (the key stays valid). Never allocate while holding the lock.
static EXIVARS: std::sync::Mutex<Option<crate::fx::FxHashMap<usize, Value>>> = std::sync::Mutex::new(None);
fn exivars() -> std::sync::MutexGuard<'static, Option<crate::fx::FxHashMap<usize, Value>>> {
    EXIVARS.lock().unwrap_or_else(|e| e.into_inner())
}
/// Does `v` store its ivar buffer in its own word (offset 16)?
#[inline(always)]
pub fn has_ivar_word(v: Value) -> bool {
    // GC and ivar storage follow the allocation's physical layout,
    // including an invalidated Ractor sender.
    let k = hdr(v).kind_bits();
    k == Kind::Object as u8 || k == Kind::Exception as u8 || k == Kind::Class as u8 || k == Kind::Module as u8 || k == Kind::IClass as u8
}
/// Current spill buffer of `v` (a non-heap value when none).
#[inline]
pub fn ivbuf_of(v: Value) -> Value {
    if has_ivar_word(v) {
        return unsafe { *((v.as_ptr() as *const u8).add(OBJ_IVARS_OFFSET) as *const Value) };
    }
    if hdr(v).flags & FL_EXIVAR == 0 {
        return Value::FALSE;
    }
    exivars().as_ref().and_then(|m| m.get(&(v.0 as usize)).copied()).unwrap_or(Value::FALSE)
}
/// Installs spill buffer `b` for `v` (barriered).
pub fn set_ivbuf(v: Value, b: Value) {
    if has_ivar_word(v) {
        unsafe { *((v.as_ptr() as *mut u8).add(OBJ_IVARS_OFFSET) as *mut Value) = b };
    } else {
        // pin first: the address is the key
        jdruby_gc::fl_set(v, FL_EXIVAR);
        let mut g = exivars();
        let m = g.get_or_insert_with(|| {
            jdruby_gc::add_weak_callback(exivar_weak);
            Default::default()
        });
        if jdruby_gc::value_is_young(v) {
            exivar_young().push(v.0 as usize);
        }
        m.insert(v.0 as usize, b);
    }
    wb(v, b);
}
/// gcx5: keys of `EXIVARS` whose object was young when its entry was made
/// or at the end of the last collection. Entries are removed only by
/// `exivar_weak`, and a young collection frees young objects only, so it
/// examines these keys instead of the whole table (thousands of old
/// entries on Rails, one header read each: 80 us per young collection).
static EXIVAR_YOUNG: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
fn exivar_young() -> std::sync::MutexGuard<'static, Vec<usize>> {
    EXIVAR_YOUNG.lock().unwrap_or_else(|e| e.into_inner())
}
unsafe fn exivar_weak(cx: &jdruby_gc::WeakCtx) {
    let mut g = exivars();
    let Some(m) = g.as_mut() else { return };
    let mut y = exivar_young();
    if cx.young_gc() {
        y.sort_unstable();
        y.dedup();
        y.retain(|&k| {
            if !m.contains_key(&k) {
                return false;
            }
            let v = Value(k as u64);
            if !cx.is_alive(v) {
                m.remove(&k);
                return false;
            }
            cx.stays_young(v)
        });
        return;
    }
    y.clear();
    m.retain(|&k, _| {
        let v = Value(k as u64);
        let alive = cx.is_alive(v);
        if alive && cx.stays_young(v) {
            y.push(k);
        }
        alive
    });
}
/// Trace part of objects without an ivar word.
#[inline]
unsafe fn tr_exivar(o: *mut Header, v: &mut Visitor) {
    if (*o).flags & FL_EXIVAR == 0 {
        return;
    }
    let mut g = exivars();
    if let Some(slot) = g.as_mut().and_then(|m| m.get_mut(&(o as usize))) {
        v.visit_slot(slot);
    }
}
#[repr(C)]
pub struct RString {
    pub b: RBasic,
    /// Bytes: inline after the header or in a JDGC buffer (see `buf`).
    pub s: StrBuf,
}
#[repr(C)]
pub struct RArray {
    pub b: RBasic,
    /// Elements: inline after the header or in a JDGC buffer (see `buf`).
    pub v: AryVec,
}
const _: () = assert!(std::mem::offset_of!(RArray, v) == crate::buf::GCVEC_OFFSET);
const _: () = assert!(std::mem::offset_of!(RString, s) == crate::buf::GCVEC_OFFSET);
#[repr(C)]
pub struct RHash {
    pub b: RBasic,
    pub h: HashData,
}
const _: () = assert!(std::mem::offset_of!(RHash, h) == crate::hash::HD_OFFSET);
#[repr(C)]
pub struct RFloat {
    pub b: RBasic,
    pub f: f64,
}
#[repr(C)]
pub struct RBignum {
    pub b: RBasic,
    pub n: BigInt,
}
#[repr(C)]
pub struct RRange {
    pub b: RBasic,
    pub beg: Value,
    pub end: Value,
    pub excl: bool,
}

pub type NativeProcFn = fn(&mut Thread, Value, &[Value], Value) -> R;

/// Proc / block / lambda. `env` (`PROC_ENV_OFFSET`) and `self_` (`PROC_SELF_OFFSET`) are read
/// inline by compiled code.
#[repr(C)]
pub struct RProc {
    pub b: RBasic,
    pub env: Value,
    pub self_: Value,
    pub code: Option<JdFn>,
    pub meta: *const FuncMeta,
    pub cref: Value,
    /// Frame holding the block literal (target of `break`).
    pub creator: *mut Frame,
    /// Method frame `return` leaves (or the lambda frame).
    pub home: *mut Frame,
    /// Block of the home method (target of `yield` inside the block).
    pub outer_blk: Value,
    /// Method entry of the home method (labels, `super`).
    pub home_me: Value,
    /// Lambda whose body lexically contains this block (`return` target), or nil.
    pub home_lambda: Value,
    pub depth: u32,
    pub lambda: bool,
    pub from_method: bool,
    /// Proc supplied through an explicit `&expr` block pass.
    pub forwarded: bool,
    /// A yield in a nested eval cannot cross an isolated Proc boundary.
    /// This survives even when the Proc has no captured environment.
    pub isolated_yield: bool,
    pub native: Option<NativeProcFn>,
    /// Native procs: captured datum (symbol for `Symbol#to_proc`, Method, ...).
    pub extra: Value,
    pub arity: i32,
    /// Meta of the home (method/top/class body) for backtrace labels.
    pub home_meta: *const FuncMeta,
    /// `data`/`env` of the creator frame when the block was made (frame reuse check).
    pub creator_data: Value,
    pub creator_env: Value,
}
const _: () = assert!(std::mem::offset_of!(RProc, env) == PROC_ENV_OFFSET);
const _: () = assert!(std::mem::offset_of!(RProc, self_) == PROC_SELF_OFFSET);
const _: () = assert!(std::mem::offset_of!(RProc, code) == jdruby_abi::PROC_CODE_OFFSET);
const _: () = assert!(std::mem::offset_of!(RProc, outer_blk) == jdruby_abi::PROC_OUTER_BLK_OFFSET);
const _: () = assert!(std::mem::offset_of!(RProc, native) == jdruby_abi::PROC_NATIVE_OFFSET);
const _: () = assert!(std::mem::size_of::<Option<JdFn>>() == 8 && std::mem::size_of::<Option<NativeProcFn>>() == 8);

/// Payload of objects whose state is plain Rust data (Regexp, Time, Method,
/// Struct, Enumerator, IO, ...).
pub trait Payload: Any {
    /// Visit every Value field with `v.visit_slot(&mut self.field)`.
    fn trace(&mut self, _v: &mut Visitor) {}
    /// Copy for `dup`/`clone`; `None` = not copyable (TypeError).
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        None
    }
    /// Malloc bytes this payload owns outside the GC heap (e.g. a compiled
    /// regexp program). Reported to the collector's pacing
    /// (`jdruby_gc::adjust_external`) when the object is made and when it is
    /// freed, so garbage holding big native data triggers collections. Must
    /// return the same value for the payload's whole life.
    fn external_size(&self) -> usize {
        0
    }
}
#[repr(C)]
pub struct RTyped {
    pub b: RBasic,
    pub p: Option<Box<dyn Payload>>,
}

// ---- Internal objects ------------------------------------------------------
pub const INT_ME: u64 = 1;
pub const INT_CREF: u64 = 2;
pub const INT_THROW: u64 = 3;
pub const INT_IVBUF: u64 = 4;
/// Element buffer of an Array / byte buffer of a String (owner-traced, see `buf`).
pub const INT_ABUF: u64 = 5;
pub const INT_SBUF: u64 = 6;
/// Entry buffer / bucket array of a Hash (owner-traced, see `hash`).
pub const INT_HBUF: u64 = 7;
pub const INT_HIDX: u64 = 8;
/// Unrendered exception backtrace (exc.rs `bt_capture`).
pub const INT_BTRAW: u64 = 9;
/// yj9: plain bytes owned by one typed payload (MatchData group offsets):
/// no Values (never scanned), never moved. Size word at +16, data at +24.
pub const INT_RAW: u64 = 10;
/// New INT_RAW object with `bytes` zeroed data bytes; returns it and the data pointer.
pub fn raw_buf(bytes: usize) -> (Value, *mut u8) {
    let size = (24 + bytes + 7) & !7;
    let p = unsafe { jdruby_gc::alloc(size, Kind::Internal as u64 | INT_RAW << FL_KIND_SHIFT, Value::FALSE) };
    unsafe {
        *((p as *mut u8).add(16) as *mut u64) = bytes as u64;
        (Value::from_ptr(p), (p as *mut u8).add(24))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Visi {
    Public = 0,
    Private = 1,
    Protected = 2,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum MeKind {
    Builtin,
    Compiled,
    AttrReader,
    AttrWriter,
    Bmethod,
    Undef,
    /// An inherited method whose visibility was changed in this class.
    ZSuper,
}
pub type RFn = fn(&mut Thread, Value, &[Value], Value) -> R;

/// Method entry. Passed as `data` to compiled methods.
#[repr(C)]
pub struct RMe {
    pub b: RBasic,
    pub owner: Value,
    pub name: Value,
    pub orig_name: Value,
    pub visi: Visi,
    pub kind: MeKind,
    /// yj4 (stack procs): a builtin that only yields to its block / passes it
    /// to calls (never stores it): may receive a frame-allocated block.
    pub blk_ok: bool,
    /// Warning[:strict_unused_block] is reported once per method definition.
    pub warned_unused_block: bool,
    pub arity: i32,
    pub func: JdFn,
    pub rfn: Option<RFn>,
    /// cg32: read through `meta()` (a set low bit = a compact lazy-def stub
    /// reference, materialised by the interpreter's hook on first use).
    /// Copying the raw value (aliases) is fine.
    pub meta_raw: *const FuncMeta,
    pub cref: Value,
    /// Bmethod: the lambda; Attr*: the ivar symbol.
    pub extra: Value,
    /// Attr*: ivar slot cache (key, idx+1) for the last receiver class.
    /// Other kinds: ic[0] holds the leaf trampoline (Builtin) or the
    /// Coverage counter index (Compiled). Copies start at zero.
    /// Bmethod entries use ic[0] for the defining Ractor number, or
    /// zero for a shareable Proc. Aliases preserve that restriction.
    /// ic[1] records the repeated owner occurrence for super.
    pub ic: [u64; 2],
}

/// cg32: turns a tagged stub reference (low bit set) into its `FuncMeta`
/// (allocates no GC object; idempotent; set by the interpreter).
pub static ME_STUB_HOOK: std::sync::OnceLock<fn(*const FuncMeta) -> *const FuncMeta> = std::sync::OnceLock::new();
/// cg32: `Method#arity` of a tagged stub reference without materialising it.
pub static ME_STUB_ARITY: std::sync::OnceLock<fn(*const FuncMeta) -> i32> = std::sync::OnceLock::new();

impl RMe {
    /// The method's `FuncMeta` (null: none). A compact stub reference is
    /// materialised and stored back.
    #[inline(always)]
    pub fn meta(&self) -> *const FuncMeta {
        let p = self.meta_raw;
        if p as usize & 1 == 0 {
            return p;
        }
        self.meta_slow(p)
    }
    #[cold]
    #[inline(never)]
    fn meta_slow(&self, p: *const FuncMeta) -> *const FuncMeta {
        let m = ME_STUB_HOOK.get().map_or(std::ptr::null(), |h| h(p));
        // SAFETY: method entries live in the GC heap (never read-only
        // memory) and are reached through raw pointers everywhere (`rme`);
        // the stored value is what every reader would compute
        unsafe { std::ptr::write_volatile(std::ptr::addr_of!(self.meta_raw) as *mut *const FuncMeta, m) };
        m
    }
}
const _: () = assert!(
    std::mem::offset_of!(RMe, kind) == jdruby_abi::ME_KIND_OFFSET
        && std::mem::offset_of!(RMe, ic) == jdruby_abi::ME_IC_OFFSET
        && std::mem::offset_of!(RMe, owner) == jdruby_abi::ME_OWNER_OFFSET
        && std::mem::offset_of!(RMe, orig_name) == jdruby_abi::ME_ORIG_NAME_OFFSET
        && std::mem::offset_of!(RMe, meta_raw) == jdruby_abi::ME_META_OFFSET
        && std::mem::offset_of!(RMe, func) == jdruby_abi::ME_FUNC_OFFSET
        // compiled code tests the `blk_ok` byte (yj5 stack procs, emit.rs)
        && std::mem::offset_of!(RMe, blk_ok) == jdruby_abi::ME_KIND_OFFSET + 1
        && MeKind::AttrReader as u8 == 2
        && MeKind::AttrWriter as u8 == 3
);
/// Lexical scope: class for `def`/constants plus the default visibility.
#[repr(C)]
pub struct RCref {
    pub b: RBasic,
    pub klass: Value,
    pub parent: Value,
    pub visi: Visi,
    pub module_func: bool,
    /// Created by instance_eval/class_eval: constant caches are bypassed.
    pub dynamic: bool,
    /// Pushed for a block evaluated by instance_exec/instance_eval/class_exec
    /// (block form, not a string eval): constant definition and lexical
    /// lookup skip it (CRuby CREF_PUSHED_BY_EVAL). Zero-initialised = false.
    pub eval_block: bool,
    /// String instance_eval also searches the receiver's immediate class
    /// before the lexical scopes of its caller.
    pub eval_receiver: bool,
}
/// Pending non-local exit (`break`/`return`/`throw`...).
#[repr(C)]
pub struct RThrow {
    pub b: RBasic,
    pub kind: u64,
    pub target: *mut Frame,
    pub target_proc: Value,
    pub tag: Value,
    pub val: Value,
}
pub const THROW_CATCH: u64 = 100;

// ---- raw access ------------------------------------------------------------
#[inline(always)]
pub fn hdr(v: Value) -> &'static mut Header {
    unsafe { &mut *v.as_ptr() }
}
#[inline(always)]
pub fn kind_of_heap(v: Value) -> u8 {
    let h = hdr(v);
    if h.flags & FL_MOVED != 0 { Kind::Object as u8 } else { h.kind_bits() }
}
#[inline(always)]
pub fn is_moved(v: Value) -> bool {
    v.is_heap() && hdr(v).flags & FL_MOVED != 0
}
#[inline(always)]
pub fn is_kind(v: Value, k: Kind) -> bool {
    if k == Kind::Object {
        v.is_heap() && kind_of_heap(v) == k as u8
    } else {
        v.is_heap() && hdr(v).flags & (KIND_MASK | FL_MOVED) == k as u64
    }
}
#[inline(always)]
pub fn kbits(v: Value) -> u64 {
    hdr(v).flags >> FL_KIND_SHIFT
}
#[inline(always)]
pub fn set_kbits(v: Value, b: u64) {
    // bits 32..64 only: never rewrites the GC byte (jdruby_gc::set_kind_bits)
    jdruby_gc::set_kind_bits(v, b);
}
macro_rules! cast {
    ($f:ident, $t:ty) => {
        #[inline(always)]
        pub fn $f(v: Value) -> &'static mut $t {
            unsafe { &mut *(v.as_ptr() as *mut $t) }
        }
    };
}
cast!(rbasic, RBasic);
cast!(rstr, RString);
/// Array object. ax1: a SPARSE Array (buf.rs ARY_SPARSE) becomes dense
/// first, so every caller sees ordinary storage; only the `sparse_*`
/// functions below read the sparse form (`rary_raw`).
#[inline(always)]
pub fn rary(v: Value) -> &'static mut RArray {
    let r = unsafe { &mut *(v.as_ptr() as *mut RArray) };
    if unsafe { (*v.as_ptr()).flags } & crate::buf::ARY_SPARSE != 0 {
        ary_densify(v);
    }
    r
}
#[inline(always)]
fn rary_raw(v: Value) -> &'static mut RArray {
    unsafe { &mut *(v.as_ptr() as *mut RArray) }
}
cast!(rhash, RHash);
cast!(rfloat, RFloat);
cast!(rbig, RBignum);
cast!(rrange, RRange);
cast!(rproc, RProc);
cast!(rtyped, RTyped);
cast!(rme, RMe);
cast!(rcref, RCref);
cast!(rthrow, RThrow);

pub fn is_internal(v: Value, sub: u64) -> bool {
    is_kind(v, Kind::Internal) && kbits(v) == sub
}
pub fn is_string(v: Value) -> bool {
    is_kind(v, Kind::String)
}
pub fn is_array(v: Value) -> bool {
    is_kind(v, Kind::Array)
}
pub fn is_hash(v: Value) -> bool {
    is_kind(v, Kind::Hash)
}
pub fn is_proc(v: Value) -> bool {
    is_kind(v, Kind::Proc)
}
pub fn is_bignum(v: Value) -> bool {
    is_kind(v, Kind::Bignum)
}
pub fn is_integer(v: Value) -> bool {
    v.is_fixnum() || is_bignum(v)
}
pub fn is_float(v: Value) -> bool {
    v.is_flonum() || is_kind(v, Kind::Float)
}
pub fn is_range(v: Value) -> bool {
    is_kind(v, Kind::Range)
}
pub fn is_symbol(v: Value) -> bool {
    v.is_static_sym()
}
pub fn is_frozen(v: Value) -> bool {
    !v.is_heap() || hdr(v).is_frozen()
}
pub fn freeze(v: Value) -> Value {
    if v.is_heap() {
        jdruby_gc::fl_set(v, FL_FROZEN);
    }
    v
}
pub fn float_val(v: Value) -> f64 {
    if v.is_flonum() { v.as_flonum() } else { rfloat(v).f }
}

/// yj9 inline payloads: a typed object whose payload type implements
/// `InlinePayload` keeps it right after its header (`RInline<T>`): no Box,
/// no malloc, no finalizer (the payload must not need Drop: Rust-heap data
/// lives in GC objects referenced by Values, traced by `Payload::trace`).
/// The header's kind bits (low byte) hold `T::TAG` (0 = boxed `RTyped`);
/// per-tag trace functions and TypeIds are registered on first use.
/// A kind whose every payload type is inline gets no finalizer at all
/// (`install_gc_hooks`), so its dead objects are never read by the sweep.
pub trait InlinePayload: Payload + Clone {
    /// 1..=63, unique per type (list below).
    const TAG: u8;
    /// `dup`/`clone` copies the payload (`Clone`); false = TypeError, like
    /// a boxed payload whose `clone_payload` is None.
    const DUP: bool = true;
}
/// Registered inline payload tags (keep unique):
/// 1 TimeData, 2 Rat, 3 Cpx, 4 StructData, 5 MethodObj, 6 Md, 7 Enum, 8 ArithSeq.
#[repr(C)]
pub struct RInline<T> {
    pub b: RBasic,
    pub p: T,
}
type InlineTrace = unsafe fn(*mut Header, &mut Visitor);
type InlineClone = unsafe fn(Value, Value) -> Value;
static INLINE_TRACE: [std::sync::atomic::AtomicUsize; 64] = [const { std::sync::atomic::AtomicUsize::new(0) }; 64];
static INLINE_CLONE: [std::sync::atomic::AtomicUsize; 64] = [const { std::sync::atomic::AtomicUsize::new(0) }; 64];
static INLINE_TID: [std::sync::OnceLock<std::any::TypeId>; 64] = [const { std::sync::OnceLock::new() }; 64];
unsafe fn inline_trace<T: InlinePayload>(o: *mut Header, v: &mut Visitor) {
    (*(o as *mut RInline<T>)).p.trace(v);
}
unsafe fn inline_clone<T: InlinePayload>(src: Value, cls: Value) -> Value {
    let p = (*(src.as_ptr() as *mut RInline<T>)).p.clone();
    inline_new(cls, kind_of_heap_kind(src), p)
}
fn kind_of_heap_kind(v: Value) -> Kind {
    unsafe { std::mem::transmute::<u8, Kind>(kind_of_heap(v)) }
}
#[inline]
fn inline_register<T: InlinePayload>() {
    const { assert!(T::TAG != 0 && T::TAG < 64 && !std::mem::needs_drop::<T>()) };
    let i = T::TAG as usize;
    if INLINE_TRACE[i].load(std::sync::atomic::Ordering::Relaxed) == 0 {
        let tid = *INLINE_TID[i].get_or_init(std::any::TypeId::of::<T>);
        assert!(tid == std::any::TypeId::of::<T>(), "jdruby: inline payload tag {i} used twice");
        if T::DUP {
            INLINE_CLONE[i].store(inline_clone::<T> as InlineClone as usize, std::sync::atomic::Ordering::Release);
        }
        INLINE_TRACE[i].store(inline_trace::<T> as InlineTrace as usize, std::sync::atomic::Ordering::Release);
    }
}
/// `JDRUBY_INLINE_PAYLOAD=0`: every typed object boxes its payload (old
/// layout, finalizers on all typed kinds).
pub fn inline_payload_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_INLINE_PAYLOAD").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
/// New typed object of `kind` with payload `p` inline (boxed when
/// `JDRUBY_INLINE_PAYLOAD=0`).
pub fn inline_new<T: InlinePayload>(class: Value, kind: Kind, p: T) -> Value {
    if !inline_payload_on() {
        return typed_new(class, kind, Box::new(p));
    }
    inline_register::<T>();
    let size = (std::mem::size_of::<RInline<T>>() + 7) & !7;
    let v = alloc_raw(size, kind, class);
    unsafe { std::ptr::write(&mut (*(v.as_ptr() as *mut RInline<T>)).p, p) };
    set_kbits(v, T::TAG as u64);
    v
}
/// Kinds whose objects are `RTyped` (boxed payload) or `RInline`.
#[inline(always)]
pub fn is_typed_kind(k: u8) -> bool {
    k == Kind::Regexp as u8
        || k == Kind::MatchData as u8
        || k == Kind::Method as u8
        || k == Kind::Struct as u8
        || k == Kind::Rational as u8
        || k == Kind::Complex as u8
        || k == Kind::Io as u8
        || k == Kind::Binding as u8
        || k == Kind::Thread as u8
        || k == Kind::Fiber as u8
        || k == Kind::Enumerator as u8
        || k == Kind::Time as u8
        || k == Kind::Set as u8
        || k == Kind::Data as u8
}
/// Inline payload tag of a typed object (0 = boxed or no payload).
#[inline(always)]
pub fn inline_tag(v: Value) -> usize {
    (kbits(v) & 0x3f) as usize
}
/// `dup`/`clone` of a typed object's payload into a new object of class
/// `cls` (`None`: not copyable).
pub fn typed_dup(v: Value, cls: Value) -> Option<Value> {
    if !is_typed_kind(kind_of_heap(v)) {
        return None;
    }
    let t = inline_tag(v);
    if t != 0 {
        let f = INLINE_CLONE[t].load(std::sync::atomic::Ordering::Acquire);
        if f != 0 {
            let f: InlineClone = unsafe { std::mem::transmute(f) };
            return Some(unsafe { f(v, cls) });
        }
        return None;
    }
    let p = rtyped(v).p.as_ref().and_then(|p| p.clone_payload())?;
    Some(typed_new(cls, kind_of_heap_kind(v), p))
}
/// Typed payload access; `None` if `v` has no payload of type `T`.
pub fn typed<T: Payload>(v: Value) -> Option<&'static mut T> {
    if !v.is_heap() {
        return None;
    }
    if !is_typed_kind(kind_of_heap(v)) {
        return None;
    }
    let t = inline_tag(v);
    if t != 0 {
        if INLINE_TID[t].get() != Some(&std::any::TypeId::of::<T>()) {
            return None;
        }
        remember_obj(v);
        return Some(unsafe { &mut (*(v.as_ptr() as *mut RInline<T>)).p });
    }
    let p = rtyped(v).p.as_mut()?;
    let a: &mut dyn Any = &mut **p;
    let r = a.downcast_mut::<T>();
    // payload stores (Struct fields, Enumerator buffers...) are not
    // individually barriered: remember the owner on every mutable access
    remember_obj(v);
    r
}

// ---- allocation --------------------------------------------------------------
#[inline]
pub fn alloc_raw(size: usize, kind: Kind, class: Value) -> Value {
    let v = unsafe { Value::from_ptr(jdruby_gc::alloc(size, kind as u64, class)) };
    let th = main_thread();
    if th.rooting {
        th.temps.push(v);
    }
    v
}
/// `alloc_raw` with extra header flags (`kind as u64 | bits`).
#[inline]
pub fn alloc_raw_flags(size: usize, flags: u64, class: Value) -> Value {
    let v = unsafe { Value::from_ptr(jdruby_gc::alloc(size, flags, class)) };
    let th = main_thread();
    if th.rooting {
        th.temps.push(v);
    }
    v
}
/// Write barrier: call after storing heap Value `v` into heap object `obj`
/// (or into an off-heap buffer `obj` owns). Prefer the barriered setters
/// (`ary_push`, `ary_set`, `hash_set`, `ivar_set_*`, `set_field`).
#[inline(always)]
pub fn wb(obj: Value, v: Value) {
    if v.is_heap() {
        unsafe { jdruby_gc::write_barrier(obj.as_ptr(), v) }
    }
}
/// Remember `obj` for bulk stores (several Values written without
/// individual barriers). Call after the stores, with no allocation between.
#[inline(always)]
pub fn remember_obj(obj: Value) {
    if obj.is_heap() && hdr(obj).flags & (jdruby_gc::GC_MARK | jdruby_gc::GC_REM) == jdruby_gc::GC_MARK {
        unsafe { jdruby_gc::remember(obj.as_ptr()) }
    }
}
/// Barriered store of a Value field of a heap object: `set_field(o, &mut rproc(o).self_, v)`.
#[inline(always)]
pub fn set_field(obj: Value, slot: &mut Value, v: Value) {
    *slot = v;
    wb(obj, v);
}
/// Plain objects (`Kind::Object`) carry `cap` inline ivar slots right after
/// `RBasic` (byte offset [`OBJ_SLOTS_OFFSET`]); `cap` is stored in the upper
/// 32 header bits (`flags >> 32`) and fixed at allocation from the class's
/// ivar count, so `@x` with ivar index `i < cap` is a load at
/// `obj + 24 + 8*i`. Unset slots hold `UNDEF`. Indexes `>= cap` live in the
/// `ivars` spill buffer at `i - cap`. Other kinds have cap 0.
pub const OBJ_SLOTS_OFFSET: usize = 24;
/// Instances of a class with no known ivars yet (first instance) get this
/// many inline slots, so its ivars do not spill (cg2 22547).
pub const OBJ_FIRST_SLOTS: usize = 6;
pub const OBJ_MIN_SLOTS: usize = 3;
pub const OBJ_MAX_SLOTS: usize = 32;
const _: () = assert!(std::mem::size_of::<RObject>() == OBJ_SLOTS_OFFSET);
#[inline(always)]
pub fn obj_inline_cap(v: Value) -> usize {
    let f = hdr(v).flags;
    if f & KIND_MASK == Kind::Object as u64 { (f >> FL_KIND_SHIFT) as usize } else { 0 }
}
#[inline(always)]
pub fn obj_slots(v: Value) -> *mut Value {
    unsafe { (v.as_ptr() as *mut u8).add(OBJ_SLOTS_OFFSET) as *mut Value }
}
/// Allocates a plain object with `cap` inline ivar slots.
#[inline]
pub fn new_object_cap(class: Value, cap: usize) -> Value {
    let v = alloc_raw(OBJ_SLOTS_OFFSET + 8 * cap, Kind::Object, class);
    let p = obj_slots(v);
    for i in 0..cap {
        unsafe { *p.add(i) = Value::UNDEF };
    }
    hdr(v).flags |= (cap as u64) << FL_KIND_SHIFT;
    v
}
/// Inline slot count for a new instance of `class` (its current ivar count).
#[inline]
pub fn class_obj_cap(class: Value) -> usize {
    let d = crate::class::cdata_raw(crate::class::real_class(class));
    let n = d.iv_names.len();
    if n != 0 {
        return n.clamp(OBJ_MIN_SLOTS, OBJ_MAX_SLOTS);
    }
    // first instances: room for the ivars `initialize` is about to set;
    // a class whose instances stay ivar-less gets the minimum (48 bytes
    // instead of 72), late ivars spill
    if d.ivless_allocs < 4 {
        d.ivless_allocs += 1;
        OBJ_FIRST_SLOTS
    } else {
        OBJ_MIN_SLOTS
    }
}
pub fn new_object(class: Value) -> Value {
    new_object_cap(class, class_obj_cap(class))
}
pub fn new_object_kind(class: Value, kind: Kind) -> Value {
    if kind == Kind::Object {
        return new_object(class);
    }
    alloc_raw(std::mem::size_of::<RObject>(), kind, class)
}
pub const ENC_UTF8: u64 = 0;
pub const ENC_BINARY: u64 = 1;
pub const ENC_ASCII: u64 = 2;
/// Inline byte capacity for a new String of `n` bytes (8 = buffer: the
/// first inline word holds the shared offset of a copy-on-write String,
/// buf.rs `is_shared`; never less than 8).
#[inline(always)]
fn str_icap(n: usize) -> usize {
    // (+1: the hidden NUL byte after the capacity, buf.rs `term`)
    if n <= str_inline_max() { (n + 8 & !7).max(8) } else { 8 }
}
/// yj8: Strings up to this many bytes keep them inside the object (one
/// allocation; CRuby embeds up to ~640 B with variable-width slots). Was 64:
/// every longer String had a separate INT_SBUF buffer (Rails: 1.1M buffers,
/// 290 MB per server run). `JDRUBY_STR_INLINE=<bytes>` (64 = old).
pub const STR_INLINE_MAX: usize = 512;
#[inline(always)]
pub fn str_inline_max() -> usize {
    static V: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
    let v = V.load(std::sync::atomic::Ordering::Relaxed);
    if v != usize::MAX {
        return v;
    }
    str_inline_max_init(&V)
}
#[cold]
fn str_inline_max_init(c: &std::sync::atomic::AtomicUsize) -> usize {
    let v = std::env::var("JDRUBY_STR_INLINE").ok().and_then(|s| s.parse::<usize>().ok()).map_or(STR_INLINE_MAX, |n| n.min(4096));
    c.store(v, std::sync::atomic::Ordering::Relaxed);
    v
}
/// New String with room for `cap` bytes (empty).
pub fn str_with_capacity(cap: usize, enc: u64, class: Value) -> Value {
    let icap = str_icap(cap);
    let v = alloc_raw(owner_size::<u8>(icap), Kind::String, class);
    unsafe { rstr(v).s.init(icap) };
    set_kbits(v, enc);
    if cap > icap {
        rstr(v).s.reserve_exact(cap);
    }
    v
}
pub fn str_new_class(b: &[u8], enc: u64, class: Value) -> Value {
    let v = str_with_capacity(b.len(), enc, class);
    rstr(v).s.extend_from_slice(b);
    v
}
/// yj9 `JDRUBY_COW=0`: substrings/dups always copy (no shared buffers).
#[inline]
pub fn cow_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_COW").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
/// New plain String (class String, encoding `enc`) of bytes `[start, start
/// + len)` of String `src`. Longer than the inline limit and `src` holding
/// a buffer: both share it copy-on-write (buf.rs `share_into`), O(1).
pub fn str_sub_shared(src: Value, start: usize, len: usize, enc: u64) -> Value {
    str_sub_shared_class(src, start, len, enc, vm().c.string)
}
pub fn str_sub_shared_class(src: Value, start: usize, len: usize, enc: u64, class: Value) -> Value {
    if len > str_inline_max() && cow_on() && !rstr(src).s.is_inline() {
        let v = alloc_raw(owner_size::<u8>(8), Kind::String, class);
        unsafe { rstr(v).s.init(8) };
        set_kbits(v, enc);
        // (the allocation may have collected: read `src` after it)
        if rstr(src).s.share_into(&mut rstr(v).s, start, len) {
            return v;
        }
        let s = &rstr(src).s;
        let tmp = s[start..start + len].to_vec();
        rstr(v).s.extend_from_slice(&tmp);
        return v;
    }
    str_new_class(&rstr(src).s[start..start + len], enc, class)
}
pub fn str_new(b: &[u8]) -> Value {
    str_new_class(b, ENC_UTF8, vm().c.string)
}
pub fn str_from(s: impl AsRef<str>) -> Value {
    str_new(s.as_ref().as_bytes())
}
pub fn str_from_vec(b: Vec<u8>, enc: u64) -> Value {
    str_new_class(&b, enc, vm().c.string)
}
pub fn str_enc(v: Value) -> u64 {
    kbits(v) & 0xff
}
pub fn str_bytes(v: Value) -> &'static mut StrBuf {
    &mut rstr(v).s
}
/// Lossy UTF-8 view of a String.
pub fn str_lossy(v: Value) -> String {
    let b: &[u8] = &rstr(v).s;
    // cpx4: valid UTF-8 (nearly always: paths, names) through the SIMD-friendly
    // validator; from_utf8_lossy's chunk iterator is several times slower
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    String::from_utf8_lossy(b).into_owned()
}
/// Inline element capacity of a new Array for `n` elements (0 = buffer).
#[inline(always)]
fn ary_icap(n: usize) -> usize {
    // (yj9: never 0: the first inline word holds the shared offset of a
    // copy-on-write Array, buf.rs `is_shared`)
    if n == 0 { ARY_EMPTY_ICAP } else if n <= ARY_INLINE_MAX { n } else { 1 }
}
/// New Array of class `class` holding elements `[start, start + len)` of
/// `src`. Above the inline limit, with `src` holding a buffer, both share it
/// copy-on-write (buf.rs `share_into`): O(1), no copy.
pub fn ary_sub_shared(src: Value, start: usize, len: usize, class: Value) -> Value {
    if len > ARY_INLINE_MAX && cow_on() && !rary(src).v.is_inline() {
        let a = alloc_raw(owner_size::<Value>(1), Kind::Array, class);
        unsafe { rary(a).v.init(1) };
        // (the allocation may have collected: read `src` after it)
        if rary(src).v.share_into(&mut rary(a).v, start, len) {
            ary_inherit(a, src);
            return a;
        }
    }
    // one copy, read after the allocation (it may collect and move `src`'s buffer)
    let a = ary_with_capacity(len, class);
    let d = &mut rary(a).v;
    unsafe {
        std::ptr::copy_nonoverlapping(rary(src).v.as_slice()[start..start + len].as_ptr(), d.as_mut_ptr_raw(), len);
        d.set_len(len);
    }
    ary_inherit(a, src);
    a
}
pub const ARY_EMPTY_ICAP: usize = 3;
pub const ARY_INLINE_MAX: usize = 16;
/// New empty Array with room for `cap` elements.
#[inline]
pub fn ary_with_capacity(cap: usize, class: Value) -> Value {
    let icap = ary_icap(cap);
    // yj11/ax1: an empty Array is both packed kinds (vacuously); the first
    // stores keep the one they fit (buf.rs unpack_for). The bits are part
    // of the allocation flags: no extra header write.
    // JDRUBY_ARRAY_EMPTY_PACK=0: an empty Array starts GENERIC.
    let fl = if ary_empty_pack_on() { Kind::Array as u64 | crate::buf::ARY_PACKED } else { Kind::Array as u64 };
    let a = alloc_raw_flags(owner_size::<Value>(icap), fl, class);
    unsafe { rary_raw(a).v.init(icap) };
    if cap > icap {
        rary(a).v.reserve_exact(cap);
    }
    a
}
/// New Array holding a copy of `s` (one bump allocation when small).
#[inline]
pub fn ary_from_slice_class(s: &[Value], class: Value) -> Value {
    let a = ary_with_capacity(s.len(), class);
    let v = &mut rary(a).v;
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr(), v.as_mut_ptr_raw(), s.len());
        v.set_len(s.len());
    }
    ary_pack(a);
    a
}
#[inline]
fn ary_empty_pack_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = ary_strategies_on() && std::env::var("JDRUBY_ARRAY_EMPTY_PACK").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
/// yj11 `JDRUBY_ARRAY_STRATEGIES=0`: every Array stays GENERIC.
#[inline]
pub fn ary_strategies_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_ARRAY_STRATEGIES").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
/// yj11: `a` holds a slice of `src`'s elements: it gets `src`'s strategy.
#[inline]
pub fn ary_inherit(a: Value, src: Value) {
    let p = rary(src).v.packed();
    let fl = unsafe { (*a.as_ptr()).flags } & crate::buf::ARY_PACKED;
    if fl != p {
        jdruby_gc::fl_clear(a, crate::buf::ARY_PACKED);
        if p != 0 && !rary(a).v.is_empty() {
            jdruby_gc::fl_set(a, p);
        }
    }
}
/// yj11: give a freshly built Array the packed strategy its elements fit
/// (buf.rs ARY_PACK_FIX / ARY_PACK_FLO). Constructors only.
#[inline]
pub fn ary_pack(a: Value) {
    let v = &rary(a).v;
    if v.is_empty() || !ary_strategies_on() || v.is_shared() {
        return;
    }
    let (mut fx, mut fl) = (true, true);
    for x in v.iter() {
        fx &= x.is_fixnum();
        fl &= x.is_flonum();
        if !fx && !fl {
            return;
        }
    }
    jdruby_gc::fl_set(a, if fx { crate::buf::ARY_PACK_FIX } else { crate::buf::ARY_PACK_FLO });
}
pub fn ary_from_slice(s: &[Value]) -> Value {
    ary_from_slice_class(s, vm().c.array)
}
pub fn ary_new_class(v: Vec<Value>, class: Value) -> Value {
    if v.is_empty() && v.capacity() != 0 {
        // `ary_new(Vec::with_capacity(n))` (map/select/... results of a known
        // length): reserve exactly once instead of doubling from 3
        return ary_with_capacity(v.capacity(), class);
    }
    ary_from_slice_class(&v, class)
}
pub fn ary_new(v: Vec<Value>) -> Value {
    ary_new_class(v, vm().c.array)
}
// ---- ax1: SPARSE Arrays (buf.rs ARY_SPARSE) ----
// Table (a hidden Array): [len, count, inline cap, lazy, key0, val0, key1,
// val1, ...]: open addressing over a power-of-two number of pairs, key =
// fixnum index or nil (free). Entries are never removed (a nil store on a
// set index keeps the entry with value nil).
const SP_HDR: usize = 4;
/// Longest SPARSE Array (dense storage counts elements in a u32).
pub const SPARSE_MAX: usize = (u32::MAX - 16) as usize;
/// `Array.new(n)` is born SPARSE from this length on.
pub const SPARSE_NEW_MIN: usize = 65536;
/// `JDRUBY_ARRAY_SPARSE=0`: no Array ever becomes SPARSE.
#[inline]
pub fn ary_sparse_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_ARRAY_SPARSE").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
#[inline(always)]
pub fn ary_is_sparse(a: Value) -> bool {
    unsafe { (*a.as_ptr()).flags & crate::buf::ARY_SPARSE != 0 }
}
/// Length of any Array (no densify).
#[inline(always)]
pub fn ary_len(a: Value) -> usize {
    if ary_is_sparse(a) { sparse_len(a) } else { rary_raw(a).v.len() }
}
/// Element `i` of any Array (no densify).
#[inline(always)]
pub fn ary_get(a: Value, i: usize) -> Option<Value> {
    if ary_is_sparse(a) {
        return if i < sparse_len(a) { Some(sparse_get(a, i)) } else { None };
    }
    rary_raw(a).v.get(i).copied()
}
#[inline(always)]
fn sp_tab(a: Value) -> &'static mut AryVec {
    &mut rary_raw(rary_raw(a).v.sparse_table()).v
}
#[inline(always)]
fn sp_slot(s: &[Value], k: usize) -> (usize, bool) {
    let m = (s.len() - SP_HDR) / 2;
    let key = Value::fixnum(k as i64);
    let mut j = ((k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - m.trailing_zeros())) as usize;
    loop {
        let e = s[SP_HDR + 2 * j];
        if e == key {
            return (j, true);
        }
        if e.is_nil() {
            return (j, false);
        }
        j = (j + 1) & (m - 1);
    }
}
fn sp_new_table(m: usize, len: usize, lazy: bool) -> Value {
    let t = ary_with_capacity(SP_HDR + 2 * m, vm().c.array);
    let v = &mut rary_raw(t).v;
    v.resize(SP_HDR + 2 * m, Value::NIL);
    let s = v.as_mut_slice();
    s[0] = Value::fixnum(len as i64);
    s[1] = Value::fixnum(0);
    s[2] = Value::fixnum(1);
    s[3] = Value::fixnum(lazy as i64);
    t
}
/// Adds index `k` (absent, non-nil `x`) to table `t` (room is guaranteed).
fn sp_insert(t: Value, k: usize, x: Value) {
    let v = &mut rary_raw(t).v;
    let (j, _) = sp_slot(v.as_slice(), k);
    let s = v.as_mut_slice();
    s[SP_HDR + 2 * j] = Value::fixnum(k as i64);
    s[1] = Value::fixnum(s[1].as_fixnum() + 1);
    v.set_at(SP_HDR + 2 * j + 1, x);
}
pub fn sparse_len(a: Value) -> usize {
    sp_tab(a).as_slice()[0].as_fixnum() as usize
}
/// Entries held (set indices; a few may hold nil).
pub fn sparse_count(a: Value) -> usize {
    sp_tab(a).as_slice()[1].as_fixnum() as usize
}
pub fn sparse_get(a: Value, i: usize) -> Value {
    let s = sp_tab(a).as_slice();
    match sp_slot(s, i) {
        (j, true) => s[SP_HDR + 2 * j + 1],
        _ => Value::NIL,
    }
}
/// The set entries in index order.
pub fn sparse_entries(a: Value) -> Vec<(usize, Value)> {
    let s = sp_tab(a).as_slice();
    let mut out = Vec::with_capacity(s[1].as_fixnum() as usize);
    let mut j = SP_HDR;
    while j < s.len() {
        if !s[j].is_nil() {
            out.push((s[j].as_fixnum() as usize, s[j + 1]));
        }
        j += 2;
    }
    out.sort_unstable_by_key(|e| e.0);
    out
}
/// `a[i] = x` on a SPARSE Array (`i < SPARSE_MAX`); grows the length, and
/// makes the Array dense once a quarter of it is set (1/256 for an Array
/// born from `Array.new(n)`: it is usually filled next).
pub fn sparse_set(a: Value, i: usize, x: Value) {
    let tv = sp_tab(a);
    let (len, cnt, lazy) = {
        let s = tv.as_slice();
        (s[0].as_fixnum() as usize, s[1].as_fixnum() as usize, s[3].as_fixnum() != 0)
    };
    let (j, found) = sp_slot(tv.as_slice(), i);
    if found {
        tv.set_at(SP_HDR + 2 * j + 1, x);
    } else if !x.is_nil() {
        let nlen = len.max(i + 1);
        let dense = if lazy { (cnt + 1) * 256 >= nlen } else { (cnt + 1) * 4 >= nlen };
        if dense {
            ary_densify(a);
            let v = &mut rary_raw(a).v;
            if i >= v.len() {
                v.resize(i + 1, Value::NIL);
            }
            v.set_at(i, x);
            return;
        }
        let m = (tv.len() - SP_HDR) / 2;
        if (cnt + 1) * 2 > m {
            // grow: `a` keeps the old table alive until the new one is in
            let nt = sp_new_table(m * 2, len, lazy);
            let old = sp_tab(a);
            rary_raw(nt).v.as_mut_slice()[2] = old.as_slice()[2];
            let mut q = SP_HDR;
            while q < old.len() {
                let (k, v) = (old.as_slice()[q], old.as_slice()[q + 1]);
                if !k.is_nil() {
                    sp_insert(nt, k.as_fixnum() as usize, v);
                }
                q += 2;
            }
            rary_raw(a).v.sparse_set_table(nt);
        }
        sp_insert(rary_raw(a).v.sparse_table(), i, x);
    }
    if i >= len {
        sp_tab(a).as_mut_slice()[0] = Value::fixnum(i as i64 + 1);
    }
}
/// Makes the plain dense Array `a` SPARSE with logical length `len`
/// (>= its length). False (nothing changed) when sparse Arrays are off or
/// `a` cannot be one (frame-allocated, too long).
pub fn ary_make_sparse(a: Value, len: usize, lazy: bool) -> bool {
    if !ary_sparse_on() || ary_is_sparse(a) || jdruby_gc::is_stack_obj(a) || len >= SPARSE_MAX {
        return false;
    }
    let set = rary_raw(a).v.iter().filter(|x| !x.is_nil()).count();
    let m = (2 * set + 2).next_power_of_two().max(16);
    // (the allocation may collect: `a` is read again after it)
    let t = sp_new_table(m, len, lazy);
    let n = rary_raw(a).v.len();
    for i in 0..n {
        let x = rary_raw(a).v.as_slice()[i];
        if !x.is_nil() {
            sp_insert(t, i, x);
        }
    }
    jdruby_gc::fl_clear(a, crate::buf::ARY_PACKED);
    let icap = rary_raw(a).v.sparse_enter();
    rary_raw(t).v.as_mut_slice()[2] = Value::fixnum(icap as i64);
    rary_raw(a).v.sparse_set_table(t);
    jdruby_gc::fl_set(a, crate::buf::ARY_SPARSE);
    true
}
/// Gives the SPARSE Array `a` ordinary dense storage (same elements).
#[cold]
#[inline(never)]
pub fn ary_densify(a: Value) {
    let v = &mut rary_raw(a).v;
    let t = v.sparse_table();
    let (len, icap) = {
        let s = rary_raw(t).v.as_slice();
        (s[0].as_fixnum() as usize, s[2].as_fixnum() as usize)
    };
    jdruby_gc::fl_clear(a, crate::buf::ARY_SPARSE);
    unsafe { v.init(icap) };
    // (may collect: the table stays reachable from this frame)
    v.resize(len, Value::NIL);
    let tv = &rary_raw(t).v;
    let mut q = SP_HDR;
    while q < tv.len() {
        let (k, x) = (tv.as_slice()[q], tv.as_slice()[q + 1]);
        if !k.is_nil() && !x.is_nil() {
            v.set_at(k.as_fixnum() as usize, x);
        }
        q += 2;
    }
    std::hint::black_box(t);
}
/// Mutable access to an Array's elements. Does not remember the array: the
/// Vec-like methods barrier their stores, and raw slice access (`DerefMut`,
/// `as_mut_ptr_raw`) remembers the owner when taken, so raw stores are covered
/// as long as no allocation happens between taking the slice and the store.
/// Reads through `ary()` never dirty the array.
#[inline(always)]
pub fn ary(v: Value) -> &'static mut AryVec {
    &mut rary(v).v
}
#[inline(always)]
pub fn ary_ref(v: Value) -> &'static AryVec {
    &rary(v).v
}
#[inline]
pub fn ary_set(a: Value, i: usize, x: Value) {
    rary(a).v.set_at(i, x);
}
/// Replaces all elements (sort!/replace/uniq!...).
pub fn ary_replace(a: Value, v: Vec<Value>) {
    rary(a).v.set_slice(&v);
}
/// Replaces the bytes of String `s` (clears the cached coderange).
pub fn str_replace_bytes(s: Value, b: &[u8]) {
    rstr(s).s.set_slice(b);
}
pub fn ary_push(a: Value, x: Value) {
    if ary_is_sparse(a) {
        let n = sparse_len(a);
        if n < SPARSE_MAX {
            return sparse_set(a, n, x);
        }
    }
    // GcVec::push barriers the slot (card-marked for large storage)
    rary(a).v.push(x);
}
pub fn hash_new_class(class: Value) -> Value {
    // yj8: an empty Hash keeps room for a few entries inside the object
    // (CRuby: ar_table in the slot): the first inserts make no INT_HBUF
    // buffer (Rails: 0.8M entry buffers per server run). JDRUBY_HASH_ICAP=0: old.
    let icap = hash_empty_icap();
    let h = alloc_raw(std::mem::size_of::<RHash>() + icap * std::mem::size_of::<crate::hash::Entry>(), Kind::Hash, class);
    unsafe {
        std::ptr::write(&mut rhash(h).h, HashData::new());
        rhash(h).h.init_inline(icap);
    }
    h
}
#[inline(always)]
fn hash_empty_icap() -> usize {
    static V: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
    let v = V.load(std::sync::atomic::Ordering::Relaxed);
    if v != usize::MAX {
        return v;
    }
    let v = std::env::var("JDRUBY_HASH_ICAP").ok().and_then(|s| s.parse::<usize>().ok()).map_or(4, |n| n.min(crate::hash::hash_inline_max()));
    V.store(v, std::sync::atomic::Ordering::Relaxed);
    v
}
pub fn hash_new() -> Value {
    hash_new_class(vm().c.hash)
}
/// Slow path of compiled inline object allocation (rtfns.rs `jd_rt_obj_new_c`).
#[no_mangle]
pub unsafe extern "C" fn jd_rt_obj_new_c(_th: *mut ThreadHead, cls: Value, cache: *mut u64) -> Value {
    let cap = class_obj_cap(cls);
    let v = new_object_cap(cls, cap);
    // cache only once the class has ivars (the first-instance guess of
    // OBJ_FIRST_SLOTS would stick otherwise)
    let known = crate::class::cdata_raw(crate::class::real_class(cls)).iv_names.len() != 0;
    if known && !cache.is_null() && OBJ_SLOTS_OFFSET + 8 * cap < jdruby_abi::GC_INLINE_MAX {
        *cache = cls.0;
        *cache.add(1) = cap as u64;
    }
    v
}
/// Tiering: for every method entry whose `meta == meta` and `func == old`
/// (all classes, singleton classes, aliases and copies), set `func = new`,
/// then bump the method serial so call caches refill. Linear in the heap
/// (walks every object); call on a Ruby thread, rarely (promotions).
pub fn me_replace_code(meta: *const FuncMeta, old: JdFn, new: JdFn) -> usize {
    let mut n = 0;
    unsafe {
        jdruby_gc::for_each_object(|o| {
            if (*o).kind_bits() == Kind::Internal as u8 && (*o).flags >> FL_KIND_SHIFT == INT_ME {
                let m = &mut *(o as *mut RMe);
                // raw: a not yet materialised stub reference keeps the tramp
                if m.meta_raw == meta && m.func as usize == old as usize {
                    m.func = new;
                    n += 1;
                }
            }
        });
    }
    vm().method_serial += 1;
    n
}
/// A Hash with room for `n` entries; up to `HASH_INLINE_MAX` of them are
/// stored inside the object (no buffer allocation).
pub fn hash_with_capacity(n: usize) -> Value {
    hash_with_capacity_class(n, vm().c.hash)
}
/// `hash_with_capacity` for a given class (`dup` of a Hash subclass sizes
/// the copy exactly: `hash_with_capacity_class(hash_len(src), cls)`).
pub fn hash_with_capacity_class(n: usize, class: Value) -> Value {
    if n == 0 {
        return hash_new_class(class);
    }
    let icap = if n <= crate::hash::hash_inline_max() { n } else { 0 };
    let h = alloc_raw(std::mem::size_of::<RHash>() + icap * std::mem::size_of::<crate::hash::Entry>(), Kind::Hash, class);
    unsafe {
        std::ptr::write(&mut rhash(h).h, HashData::new());
        rhash(h).h.init_inline(icap);
    }
    if icap == 0 && n != 0 {
        rhash(h).h.reserve(n);
    }
    h
}
pub fn float_new(f: f64) -> Value {
    if let Some(v) = Value::flonum(f) {
        return v;
    }
    let v = alloc_raw(std::mem::size_of::<RFloat>(), Kind::Float, vm().c.float);
    rfloat(v).f = f;
    freeze(v)
}
pub fn range_new(b: Value, e: Value, excl: bool) -> Value {
    let v = alloc_raw(std::mem::size_of::<RRange>(), Kind::Range, vm().c.range);
    let r = rrange(v);
    r.beg = b;
    r.end = e;
    r.excl = excl;
    freeze(v)
}
pub fn typed_new(class: Value, kind: Kind, p: Box<dyn Payload>) -> Value {
    let v = alloc_raw(std::mem::size_of::<RTyped>(), kind, class);
    let ext = p.external_size();
    if ext != 0 {
        jdruby_gc::adjust_external(ext as isize);
    }
    unsafe { std::ptr::write(&mut rtyped(v).p, Some(p)) };
    v
}
pub fn proc_alloc() -> Value {
    let v = alloc_raw(std::mem::size_of::<RProc>(), Kind::Proc, vm().c.proc_);
    let p = rproc(v);
    p.env = Value::NIL;
    p.self_ = Value::NIL;
    p.cref = Value::NIL;
    p.outer_blk = Value::NIL;
    p.home_me = Value::NIL;
    p.home_lambda = Value::NIL;
    p.extra = Value::NIL;
    p.creator_data = Value::NIL;
    p.creator_env = Value::NIL;
    p.arity = -1;
    v
}
/// Native proc (e.g. `Symbol#to_proc`, `Method#to_proc`).
pub fn native_proc(f: NativeProcFn, extra: Value, arity: i32, lambda: bool) -> Value {
    let v = proc_alloc();
    let p = rproc(v);
    p.native = Some(f);
    p.extra = extra;
    p.arity = arity;
    p.lambda = lambda;
    v
}
pub fn cref_new(klass: Value, parent: Value) -> Value {
    let v = alloc_raw(std::mem::size_of::<RCref>(), Kind::Internal, Value::FALSE);
    set_kbits(v, INT_CREF);
    let c = rcref(v);
    c.klass = klass;
    c.parent = parent;
    c.visi = Visi::Public;
    v
}

// ---- GC hooks ----------------------------------------------------------------
/// Debug builds: the object being traced, reported if JDGC's "precise visit
/// of non-object" assertion fires (see `install_debug_panic_hook`).
#[cfg(debug_assertions)]
pub static TRACING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[inline(always)]
fn tracing(_o: *mut Header) {
    #[cfg(debug_assertions)]
    TRACING.store(_o as usize, std::sync::atomic::Ordering::Relaxed);
}
#[cfg(debug_assertions)]
pub(crate) fn install_debug_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let o = TRACING.load(std::sync::atomic::Ordering::Relaxed);
        if o != 0 {
            let h = unsafe { &*(o as *const Header) };
            let k = h.flags & 0xff;
            let cls = if h.class.is_heap() && (k as u8) != Kind::Env as u8 && (k as u8) != Kind::Internal as u8 { class_name(h.class) } else { String::new() };
            let extra = if k as u8 == Kind::Array as u8 {
                let a = unsafe { &*(o as *const RArray) };
                format!(" len={} elems={:x?}", a.v.len(), &a.v[..a.v.len().min(8)])
            } else {
                String::new()
            };
            eprintln!("jdruby: last traced object {o:#x} kind={k} kbits={} class={cls}{extra}", h.flags >> 32);
        }
        prev(info)
    }));
}
unsafe fn tr_basic(o: *mut Header, v: &mut Visitor) {
    tracing(o);
    let b = &mut *(o as *mut RBasic);
    v.visit_slot(&mut b.h.class);
    if has_ivar_word(Value::from_ptr(o)) {
        v.visit_slot(&mut *((o as *mut u8).add(OBJ_IVARS_OFFSET) as *mut Value));
    } else {
        tr_exivar(o, v);
    }
}
unsafe fn tr_object(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    let cap = ((*o).flags >> FL_KIND_SHIFT) as usize;
    v.visit_slice((o as *mut u8).add(OBJ_SLOTS_OFFSET) as *mut Value, cap);
}
unsafe fn fin_basic(_o: *mut Header) {}
unsafe fn tr_class(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    let c = &*(o as *mut RClass);
    if !c.d.is_null() {
        (*(c.d as *mut ClassData)).trace(v);
    }
}
unsafe fn fin_class(o: *mut Header) {
    fin_basic(o);
    let c = &mut *(o as *mut RClass);
    if !c.d.is_null() {
        crate::class::unregister_class_data(c.d as *mut ClassData);
        drop(Box::from_raw(c.d as *mut ClassData));
    }
}
unsafe fn tr_ary(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    (*(o as *mut RArray)).v.trace(v);
}
unsafe fn tr_str(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    (*(o as *mut RString)).s.trace(v);
}
unsafe fn tr_hash(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    (*(o as *mut RHash)).h.trace(v);
}
unsafe fn fin_big(o: *mut Header) {
    fin_basic(o);
    std::ptr::drop_in_place(&mut (*(o as *mut RBignum)).n);
}
unsafe fn tr_range(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    let r = &mut *(o as *mut RRange);
    v.visit_slot(&mut r.beg);
    v.visit_slot(&mut r.end);
}
unsafe fn tr_proc(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    let p = &mut *(o as *mut RProc);
    for x in [
        &mut p.env,
        &mut p.self_,
        &mut p.cref,
        &mut p.outer_blk,
        &mut p.home_me,
        &mut p.home_lambda,
        &mut p.extra,
        &mut p.creator_data,
        &mut p.creator_env,
    ] {
        v.visit_slot(x);
    }
}
unsafe fn tr_env(o: *mut Header, v: &mut Visitor) {
    tracing(o);
    let e = &mut *(o as *mut EnvHead);
    v.visit_slot(&mut e.parent);
    let slots = (o as *mut u8).add(ENV_SLOTS_OFFSET) as *mut Value;
    v.visit_slice(slots, e.len as usize);
}
unsafe fn tr_typed(o: *mut Header, v: &mut Visitor) {
    tr_basic(o, v);
    let t = (((*o).flags >> FL_KIND_SHIFT) & 0x3f) as usize;
    if t != 0 {
        let f = INLINE_TRACE[t].load(std::sync::atomic::Ordering::Acquire);
        if f != 0 {
            let f: InlineTrace = std::mem::transmute(f);
            f(o, v);
        }
        return;
    }
    if let Some(p) = &mut (*(o as *mut RTyped)).p {
        p.trace(v);
    }
}
unsafe fn fin_typed(o: *mut Header) {
    fin_basic(o);
    if (*o).flags >> FL_KIND_SHIFT & 0x3f != 0 {
        // inline payload: nothing to drop
        return;
    }
    if let Some(p) = &(*(o as *mut RTyped)).p {
        let ext = p.external_size();
        if ext != 0 {
            jdruby_gc::adjust_external(-(ext as isize));
        }
    }
    std::ptr::drop_in_place(&mut (*(o as *mut RTyped)).p);
}
unsafe fn tr_internal(o: *mut Header, v: &mut Visitor) {
    tracing(o);
    let h = &*o;
    match h.flags >> FL_KIND_SHIFT {
        INT_ME => {
            let m = &mut *(o as *mut RMe);
            for x in [&mut m.owner, &mut m.name, &mut m.orig_name, &mut m.cref, &mut m.extra] {
                v.visit_slot(x);
            }
        }
        INT_CREF => {
            let c = &mut *(o as *mut RCref);
            v.visit_slot(&mut c.klass);
            v.visit_slot(&mut c.parent);
        }
        INT_IVBUF => {
            let n = (*(o as *mut RIvBuf)).len as usize;
            v.visit_slice((o as *mut u8).add(IVBUF_SLOTS_OFFSET) as *mut Value, n);
        }
        INT_BTRAW => {
            // word 2 of each record is the only Value (a method entry or nil)
            let n = *((o as *const u8).add(16) as *const u64) as usize;
            let d = (o as *mut u8).add(crate::exc::BT_DATA_OFFSET) as *mut Value;
            for i in 0..n {
                v.visit_slot(&mut *d.add(i * crate::exc::BT_WORDS + 2));
            }
        }
        INT_THROW => {
            let t = &mut *(o as *mut RThrow);
            for x in [&mut t.target_proc, &mut t.tag, &mut t.val] {
                v.visit_slot(x);
            }
        }
        _ => {}
    }
}

/// GC diagnostics: the name of a class object (no Ruby calls).
fn describe_class(w: u64) -> String {
    let c = Value(w);
    if !is_class_or_module(c) {
        return format!("{w:#x} (kind {}, not a class)", hdr(c).flags & 0xff);
    }
    let d = crate::class::cdata(c);
    match &d.name {
        Some(n) => n.clone(),
        None if d.singleton => format!("singleton class {w:#x}"),
        None => format!("anonymous {w:#x}"),
    }
}

/// GC diagnostics (verifier reports, crash1): class + String bytes / Hash
/// size and first String keys (no Ruby calls, no allocation in the heap).
fn describe_obj(w: u64) -> String {
    let v = Value(w);
    let mut s = describe_class(hdr(v).class.0);
    let k = hdr(v).flags & 0xff;
    if k == Kind::String as u64 {
        let b: &[u8] = &rstr(v).s;
        s += &format!(" {:?} (len {})", String::from_utf8_lossy(&b[..b.len().min(60)]), b.len());
    } else if k == Kind::Hash as u64 {
        let d = &rhash(v).h;
        let (ba, bf, cap) = d.buf_info();
        s += &format!(" live={} n={} cap={cap} buf={ba:#x} buf_flags={bf:#x}", d.live, d.entries().len());
        for e in d.entries().iter().filter(|e| e.key.is_heap() && hdr(e.key).flags & 0xff == Kind::String as u64).take(3) {
            let b: &[u8] = &rstr(e.key).s;
            s += &format!(" key {:?}", String::from_utf8_lossy(&b[..b.len().min(30)]));
        }
    }
    s
}

pub(crate) fn install_gc_hooks() {
    jdruby_gc::set_describe_hook(describe_class);
    jdruby_gc::set_describe_obj_hook(describe_obj);
    use jdruby_gc::set_kind_hooks as k;
    k(Kind::Object as u8, Some(tr_object), None);
    k(Kind::Exception as u8, Some(tr_basic), None);
    k(Kind::Class as u8, Some(tr_class), Some(fin_class));
    k(Kind::Module as u8, Some(tr_class), Some(fin_class));
    k(Kind::IClass as u8, Some(tr_class), Some(fin_class));
    k(Kind::String as u8, Some(tr_str), None);
    k(Kind::Array as u8, Some(tr_ary), None);
    // Hash storage lives in the GC heap (hash.rs): no finalizer
    k(Kind::Hash as u8, Some(tr_hash), None);
    k(Kind::Float as u8, Some(tr_basic), None);
    k(Kind::Bignum as u8, Some(tr_basic), Some(fin_big));
    k(Kind::Range as u8, Some(tr_range), None);
    k(Kind::Proc as u8, Some(tr_proc), None);
    k(Kind::Env as u8, Some(tr_env), None);
    k(Kind::Internal as u8, Some(tr_internal), None);
    for kd in [
        Kind::Regexp,
        Kind::MatchData,
        Kind::Method,
        Kind::Struct,
        Kind::Rational,
        Kind::Complex,
        Kind::Io,
        Kind::Binding,
        Kind::Thread,
        Kind::Fiber,
        Kind::Enumerator,
        Kind::Time,
        Kind::Set,
        Kind::Data,
    ] {
        // yj9: kinds whose payload types are all InlinePayload have nothing
        // to drop: no finalizer, the sweep never reads their dead objects
        let all_inline = inline_payload_on() && matches!(kd, Kind::Time | Kind::Rational | Kind::Complex | Kind::Method | Kind::MatchData);
        k(kd as u8, Some(tr_typed), if all_inline { None } else { Some(fin_typed) });
    }
    install_move_hooks();
}

// ---- Evacuation (jdruby-gc collect.rs "Evacuation") -------------------------------
// Kinds JDGC may move: plain data whose only pointers into themselves are
// the inline storage pointers rebased below. Never moved: classes, modules,
// method entries, crefs (inline caches and compiled code hold their
// addresses), procs/envs (compiled frames), payload kinds (Box data may
// hold back-pointers), symbols, exceptions. Per object, JDGC also refuses
// pinned (conservative roots), `GC_NOMOVE` (address escaped),
// `FL_FINALIZE` and `FL_EXIVAR` (tables keyed by address) objects.
unsafe fn can_move_any(_o: *mut Header) -> bool {
    !JDRUBY_NO_EVAC_KIND.load(std::sync::atomic::Ordering::Relaxed)
}
unsafe fn can_move_internal(o: *mut Header) -> bool {
    can_move_any(o) && matches!((*o).flags >> FL_KIND_SHIFT, INT_ABUF | INT_SBUF | INT_HBUF | INT_HIDX | INT_IVBUF)
}
unsafe fn moved_ary(old: *mut Header, new: *mut Header) {
    (*(new as *mut RArray)).v.moved_from(old);
}
unsafe fn moved_str(old: *mut Header, new: *mut Header) {
    (*(new as *mut RString)).s.moved_from(old);
}
unsafe fn moved_hash(old: *mut Header, new: *mut Header) {
    (*(new as *mut RHash)).h.moved_from(old);
}
/// `JDRUBY_GC_EVAC_KINDS=0`: no runtime kind is movable (bisecting aid).
static JDRUBY_NO_EVAC_KIND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn install_move_hooks() {
    use jdruby_gc::set_move_hooks as m;
    // `JDRUBY_GC_EVAC_KINDS=1,7`: only these kind numbers move (bisecting)
    let only: Option<Vec<u8>> = std::env::var("JDRUBY_GC_EVAC_KINDS").ok().map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect());
    if only.as_ref().is_some_and(|o| o.is_empty() || o == &[0]) {
        JDRUBY_NO_EVAC_KIND.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let on = |k: Kind| only.as_ref().is_none_or(|o| o.contains(&(k as u8)));
    let hooks: [(Kind, jdruby_gc::CanMoveFn, Option<jdruby_gc::MoveFn>); 8] = [
        (Kind::Object, can_move_any, None),
        (Kind::Float, can_move_any, None),
        (Kind::Bignum, can_move_any, None),
        (Kind::Range, can_move_any, None),
        (Kind::Array, can_move_any, Some(moved_ary)),
        (Kind::String, can_move_any, Some(moved_str)),
        (Kind::Hash, can_move_any, Some(moved_hash)),
        (Kind::Internal, can_move_internal, None),
    ];
    for (k, can, mv) in hooks {
        if on(k) {
            m(k as u8, Some(can), mv);
        }
    }
}

/// RSTRUCT_SET on a Data instance from C (jdruby-capi rb_struct_aset; Data has no #[]=):
/// set by core (struct_.rs init_data). Returns false when `obj` is not a struct payload.
pub static mut STRUCT_SET_HOOK: Option<fn(Value, usize, Value) -> bool> = None;
