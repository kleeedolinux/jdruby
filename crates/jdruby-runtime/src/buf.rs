//! Element storage of Arrays and Strings, kept inside the GC heap.
//!
//! `GcVec<T>` is embedded in its owner object at byte offset
//! [`GCVEC_OFFSET`] (right after `RBasic`), followed by `icap` inline
//! elements (fixed at allocation). Layout (all offsets from the owner):
//!
//! | off | field | meaning |
//! |-----|-------|---------|
//! | 16  | `ptr: *mut T` | elements: `owner+32` (inline) or `buf+24` |
//! | 24  | `len: u32` | element count |
//! | 28  | `cap: u32` | capacity of the storage `ptr` points into |
//! | 32  | inline elements (count fixed at allocation) | |
//!
//! (jdruby-abi `ARY_*_OFFSET`.) `ptr == owner+32` <=> inline (then `cap` is
//! the inline capacity).
//!
//! When `len` outgrows `cap`, a buffer object is allocated from JDGC
//! (`Kind::Internal`, sub-kind `INT_ABUF`/`INT_SBUF`, header + `cap: u64`,
//! data at +24) with doubled capacity and the elements are copied; the old
//! buffer becomes garbage. A buffer is owned by exactly one object, which
//! marks it while tracing (`buf = ptr - 24`) and traces the elements itself,
//! so buffers need no trace hook and no finalizer. Big buffers land in the
//! large-object space automatically.
//!
//! Write barriers: stores through the Vec-like methods are barriered on the
//! owner; raw stores through `DerefMut` / `as_mut_ptr_raw` remember the owner
//! at that call (stores must follow before any allocation). Reads through
//! `ary()` (Deref, `len`, `clone`, `iter`) never remember.
use crate::obj::{remember_obj, wb, INT_ABUF, INT_SBUF};

/// yj11 Array storage strategies (header bits 26/27, free common bits; one
/// `test` imm32 with FL_FROZEN in the JIT guards). PACK_FIX: every element
/// in `[0, len)` is a fixnum; PACK_FLO: every element is a flonum. Packed
/// Arrays are not traced element-wise (no heap references). Any store that
/// does not fit, and every raw mutable access (`DerefMut`, `as_mut_slice`,
/// `as_mut_ptr_raw`: C API RARRAY_PTR), drops the bits first; a GENERIC
/// Array never becomes packed again, so slices handed out stay valid.
/// Only constructors set the bits (obj.rs `ary_pack`); the elements are
/// ordinary Values either way, so reads need no conversion.
pub const ARY_PACK_FIX: u64 = 1 << 26;
pub const ARY_PACK_FLO: u64 = 1 << 27;
pub const ARY_PACKED: u64 = ARY_PACK_FIX | ARY_PACK_FLO;
/// ax1 SPARSE Array (header bit 28): the Array has a logical length and few
/// set elements, kept in a hidden table Array (obj.rs `sparse_*`). Its GcVec
/// is empty inline storage with `cap == 0` (`n == 0`, `ptr` = inline), and
/// the first inline word holds the table. Every inline JIT path therefore
/// misses (reads are out of range, pushes have no room) and asks the runtime;
/// every Rust access through `rary()` / `ary()` / `ary_ref()` makes the
/// Array dense first (obj.rs `ary_densify`). Never set together with the
/// packed bits. Kill switch `JDRUBY_ARRAY_SPARSE=0`.
pub const ARY_SPARSE: u64 = 1 << 28;
use jdruby_abi::{Header, Kind, Value};
use std::ops::{Bound, Deref, DerefMut, RangeBounds};

/// A builtin copied Values of an Array into Rust heap memory (`clone`,
/// `split_off`, `drain`): root them on the temps net (vm.rs) until the
/// outermost builtin returns. The copy is often the only reference left
/// that the collector could see: the source Array may be a dead temporary
/// (Enumerable#flat_map copies each block result, `for e in ary(x).clone()`,
/// and its pushes allocate; with `x` dead in a register, fresh elements of
/// `x` were freed and the dangling copies pushed: Bundler's
/// SpecGroup#dependencies in `rails new`), or the builtin removes them from
/// it. Outside builtins (`rooting` off) callers root explicitly.
#[inline]
fn root_snapshot<T: Elem>(v: &[T]) {
    if T::IS_VALUE {
        let th = crate::vm::main_thread();
        if th.rooting {
            let vs: &[Value] = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const Value, v.len()) };
            th.temps.extend(vs.iter().copied().filter(|x| x.is_heap()));
        }
    }
}

pub const GCVEC_OFFSET: usize = jdruby_abi::ARY_PTR_OFFSET;
pub const GCVEC_PTR_OFFSET: usize = jdruby_abi::ARY_PTR_OFFSET;
pub const GCVEC_LEN_OFFSET: usize = jdruby_abi::ARY_LEN_OFFSET;
pub const GCVEC_CAP_OFFSET: usize = jdruby_abi::ARY_CAP_OFFSET;
pub const GCVEC_INLINE_OFFSET: usize = jdruby_abi::ARY_INLINE_OFFSET;
const _: () = assert!(GCVEC_LEN_OFFSET == GCVEC_PTR_OFFSET + 8 && GCVEC_CAP_OFFSET == GCVEC_LEN_OFFSET + 4 && GCVEC_INLINE_OFFSET == GCVEC_CAP_OFFSET + 4);
pub const BUF_DATA_OFFSET: usize = 24;
/// yj8 deque (Arrays): elements removed at the front leave `ptr` advanced
/// inside the buffer. The dead slot `ptr[-1]` then holds `DEQ_TAG | front
/// << 1 | 1` (`front` = dead slots before `ptr`; odd, so a racy reader
/// sees a fixnum); with `front == 0`, `ptr[-1]` is the buffer's capacity
/// word (bit 63 never set). The buffer's capacity word stays the TOTAL
/// capacity (its object size); `cap` is the capacity from `ptr`.
const DEQ_TAG: u64 = 1 << 63;
/// `JDRUBY_ARRAY_DEQUE=0`: front removals memmove as before.
fn deque_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_ARRAY_DEQUE").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}

/// `JDRUBY_SPLICE_INPLACE=0`: splice copies the whole storage as before.
fn splice_inplace_on() -> bool {
    static V: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match V.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("JDRUBY_SPLICE_INPLACE").as_deref() != Ok("0");
            V.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}

pub trait Elem: Copy + 'static {
    const SUB: u64;
    const IS_VALUE: bool;
    /// Hidden slots after `cap` (Strings: 1, the C NUL terminator).
    const EXTRA: usize;
    fn zero() -> Self;
}
impl Elem for Value {
    const SUB: u64 = INT_ABUF;
    const IS_VALUE: bool = true;
    const EXTRA: usize = 0;
    fn zero() -> Self {
        Value::NIL
    }
}
impl Elem for u8 {
    const SUB: u64 = INT_SBUF;
    const IS_VALUE: bool = false;
    const EXTRA: usize = 1;
    fn zero() -> Self {
        0
    }
}

#[repr(C)]
pub struct GcVec<T: Elem> {
    ptr: *mut T,
    n: u32,
    cap: u32,
}
pub type AryVec = GcVec<Value>;
pub type StrBuf = GcVec<u8>;
const _: () = assert!(std::mem::size_of::<AryVec>() == GCVEC_INLINE_OFFSET - GCVEC_OFFSET);

/// Bytes of an owner object with `icap` inline elements.
pub const fn owner_size<T>(icap: usize) -> usize {
    (GCVEC_INLINE_OFFSET + icap * std::mem::size_of::<T>() + 7) & !7
}

impl<T: Elem> GcVec<T> {
    #[inline(always)]
    fn owner_ptr(&self) -> *mut Header {
        unsafe { (self as *const Self as *mut u8).sub(GCVEC_OFFSET) as *mut Header }
    }
    #[inline(always)]
    pub fn owner(&self) -> Value {
        unsafe { Value::from_ptr(self.owner_ptr()) }
    }
    #[inline(always)]
    fn inline_ptr(&self) -> *mut T {
        unsafe { (self as *const Self as *mut u8).add(GCVEC_INLINE_OFFSET - GCVEC_OFFSET) as *mut T }
    }
    #[inline(always)]
    pub fn is_inline(&self) -> bool {
        self.ptr == self.inline_ptr()
    }
    /// yj9 copy-on-write: `ptr` points into a buffer object that other
    /// owners may share (slices, dups). Shared state: `cap == 0`, `ptr`
    /// non-null and not inline; the byte offset of `ptr` from the buffer
    /// object start is kept in the first inline word (every owner that can
    /// hold a buffer has >= 8 inline bytes: obj.rs str_icap / ary_icap).
    /// A shared buffer is never written: every store copies first
    /// (`unshare`), so all sharers keep seeing the bytes they were made of.
    #[inline(always)]
    pub fn is_shared(&self) -> bool {
        self.cap == 0 && !self.ptr.is_null() && !self.is_inline()
    }
    #[inline(always)]
    fn shared_off(&self) -> usize {
        unsafe { *(self.inline_ptr() as *const u64) as usize }
    }
    /// Copies shared elements into storage of this owner alone.
    #[inline(always)]
    pub fn unshare(&mut self) {
        if self.cap == 0 && !self.ptr.is_null() && !self.is_inline() {
            self.unshare_slow();
        }
    }
    #[cold]
    #[inline(never)]
    fn unshare_slow(&mut self) {
        let min = if T::IS_VALUE { 4 } else { 24 };
        self.grow_exact((self.n as usize).max(min));
    }
    /// Makes `self` (buffer-backed) shared and points `dst` (a fresh owner
    /// with >= 8 inline bytes, empty) at elements `[start, start + len)`.
    /// Returns false (nothing changed) when `self` is inline or empty.
    pub fn share_into(&mut self, dst: &mut GcVec<T>, start: usize, len: usize) -> bool {
        if self.is_inline() || self.ptr.is_null() || start + len > self.n as usize {
            return false;
        }
        if !self.is_shared() {
            let off = self.data_off();
            unsafe { *(self.inline_ptr() as *mut u64) = off as u64 };
            self.cap = 0;
        }
        let off = self.shared_off() + start * std::mem::size_of::<T>();
        unsafe {
            *(dst.inline_ptr() as *mut u64) = off as u64;
            dst.ptr = self.ptr.add(start);
        }
        dst.n = len as u32;
        dst.cap = 0;
        if let Some(b) = dst.buffer() {
            wb(dst.owner(), b);
        }
        true
    }
    /// Dead element slots before `ptr` in the buffer (deque front).
    #[inline(always)]
    fn front(&self) -> usize {
        if !T::IS_VALUE || self.is_inline() || self.ptr.is_null() || self.cap == 0 {
            return 0;
        }
        let w = unsafe { *(self.ptr as *const u64).sub(1) };
        if w & DEQ_TAG != 0 { ((w & !DEQ_TAG) >> 1) as usize } else { 0 }
    }
    /// Offset of `ptr` from the start of its buffer object.
    #[inline(always)]
    fn data_off(&self) -> usize {
        if self.is_shared() {
            return self.shared_off();
        }
        BUF_DATA_OFFSET + self.front() * std::mem::size_of::<T>()
    }
    /// The buffer object holding the elements, if not inline.
    #[inline(always)]
    pub fn buffer(&self) -> Option<Value> {
        if self.is_inline() || self.ptr.is_null() {
            None
        } else {
            Some(unsafe { Value::from_ptr((self.ptr as *mut u8).sub(self.data_off()) as *mut Header) })
        }
    }
    /// Front removal of `k` elements without moving the rest (buffer only).
    fn advance_front(&mut self, k: usize) {
        let f = self.front() + k;
        unsafe {
            self.ptr = self.ptr.add(k);
            *(self.ptr as *mut u64).sub(1) = DEQ_TAG | (f as u64) << 1 | 1;
        }
        self.n -= k as u32;
        self.cap -= k as u32;
    }
    /// Inserts `s` before the first element (Arrays: Array#unshift). Uses
    /// the dead front slots; without room, the elements move once into a
    /// buffer with head room as big as the array (amortised O(1) per
    /// element, like push). Returns false (caller falls back) when the
    /// deque is off or this is not an Array.
    pub fn prepend(&mut self, s: &[T]) -> bool {
        if !T::IS_VALUE || !deque_on() || s.is_empty() {
            return false;
        }
        if self.is_shared() {
            // `s` may point into the shared buffer: it stays valid (nobody
            // writes it), but the copy is ours alone
            self.unshare();
        }
        let k = s.len();
        let n = self.n as usize;
        if self.is_inline() || self.ptr.is_null() || self.front() < k {
            // new buffer: [room | s | elements | tail]; `s` may point into
            // our storage, the allocation may collect: copy it first
            let tmp = s.to_vec();
            let room = n.max(k).max(4);
            let total = room + k + n + n.max(4);
            assert!(total < u32::MAX as usize, "jdruby: Array too large");
            let bytes = (BUF_DATA_OFFSET + total * std::mem::size_of::<T>() + 7) & !7;
            let b = unsafe { jdruby_gc::alloc(bytes, Kind::Internal as u64 | (T::SUB << jdruby_abi::FL_KIND_SHIFT), Value::FALSE) };
            let old = self.buffer();
            let old_front = self.front();
            unsafe {
                *((b as *mut u8).add(16) as *mut u64) = total as u64;
                let data = (b as *mut u8).add(BUF_DATA_OFFSET) as *mut T;
                let np = data.add(room + k);
                std::ptr::copy_nonoverlapping(self.ptr, np, n);
                let _ = old_front;
                self.ptr = np;
                *(np as *mut u64).sub(1) = DEQ_TAG | ((room + k) as u64) << 1 | 1;
            }
            self.cap = (total - room - k) as u32;
            // the old buffer's cards are not at the same slot offsets
            self.install_buffer(None);
            if let Some(o) = old {
                unsafe { jdruby_gc::retire_buffer(o.as_ptr()) };
            }
            return self.prepend(&tmp);
        }
        let f = self.front() - k;
        unsafe {
            self.ptr = self.ptr.sub(k);
            std::ptr::copy_nonoverlapping(s.as_ptr(), self.ptr, k);
            if f != 0 {
                *(self.ptr as *mut u64).sub(1) = DEQ_TAG | (f as u64) << 1 | 1;
            }
        }
        self.n += k as u32;
        self.cap += k as u32;
        self.barrier_range(0, k);
        true
    }
    /// Gives the dead front slots back to the tail (memmove to the buffer
    /// start); the moved elements are barriered.
    fn compact_front(&mut self) {
        let f = self.front();
        if f == 0 {
            return;
        }
        unsafe {
            let base = self.ptr.sub(f);
            std::ptr::copy(self.ptr, base, self.n as usize);
            self.ptr = base;
        }
        self.cap += f as u32;
        self.barrier_range_keep(0, self.n as usize);
    }
    /// Trace hook part of the owner: the buffer (through the data pointer,
    /// so an evacuated buffer updates it) and, for Values, the elements.
    pub(crate) unsafe fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        if !self.is_inline() && !self.ptr.is_null() {
            let off = self.data_off();
            v.visit_derived(&mut self.ptr as *mut *mut T as *mut usize, off);
        }
        // yj11: a packed Array holds only fixnums / flonums: nothing to trace
        if T::IS_VALUE && self.packed() == 0 {
            v.visit_slice(self.ptr as *mut Value, self.n as usize);
        }
        // ax1: a SPARSE Array references its table from the first inline word
        if T::IS_VALUE && (*self.owner_ptr()).flags & ARY_SPARSE != 0 {
            v.visit_slice(self.inline_ptr() as *mut Value, 1);
        }
    }
    /// The owner was copied from `old` (evacuation): rebase inline storage.
    pub(crate) unsafe fn moved_from(&mut self, old: *mut Header) {
        let old_inline = (old as *mut u8).add(GCVEC_INLINE_OFFSET) as *mut T;
        if self.ptr == old_inline {
            self.ptr = self.inline_ptr();
        }
    }
    /// ax1: the hidden table of a SPARSE Array.
    #[inline(always)]
    pub fn sparse_table(&self) -> Value {
        unsafe { *(self.inline_ptr() as *const Value) }
    }
    /// ax1: installs table `t` (the owner is small: plain barrier).
    pub fn sparse_set_table(&mut self, t: Value) {
        unsafe { *(self.inline_ptr() as *mut Value) = t };
        wb(self.owner(), t);
    }
    /// ax1: drops the storage (the elements were copied to the table):
    /// empty inline, `cap == 0`. Returns the inline capacity to restore
    /// (`init`) when the Array becomes dense again (>= 1: obj.rs ary_icap).
    pub fn sparse_enter(&mut self) -> usize {
        let icap = if self.is_inline() { (self.cap as usize).max(1) } else { 1 };
        self.ptr = self.inline_ptr();
        self.n = 0;
        self.cap = 0;
        icap
    }
    /// Initialise freshly allocated (zeroed) storage with `icap` inline slots.
    #[inline(always)]
    pub unsafe fn init(&mut self, icap: usize) {
        self.ptr = self.inline_ptr();
        self.n = (0) as u32;
        self.cap = icap.saturating_sub(T::EXTRA) as u32;
    }
    #[inline(always)]
    pub fn len(&self) -> usize {
        (self.n as usize)
    }
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        (self.n as usize) == 0
    }
    #[inline(always)]
    pub fn capacity(&self) -> usize {
        self.cap as usize
    }
    /// yj10/compat7 C-API invariant: an owned String buffer always has a
    /// hidden byte after `cap` (T::EXTRA) and `buf[len] == 0` after every
    /// length-changing op, so RSTRING_PTR is a C string without a copy.
    /// Shared (COW) buffers are not written (capi unshares them).
    #[inline(always)]
    fn term(&mut self) {
        if !T::IS_VALUE && self.cap != 0 && !self.ptr.is_null() {
            unsafe { *(self.ptr as *mut u8).add(self.n as usize) = 0 };
        }
    }
    /// Raw element pointer (valid until the next growth). Remembers the
    /// owner: stores through it are unbarriered.
    #[inline(always)]
    pub fn as_mut_ptr_raw(&mut self) -> *mut T {
        self.unshare();
        self.unpack_all();
        if T::IS_VALUE {
            remember_obj(self.owner());
        }
        self.ptr
    }
    #[inline(always)]
    pub fn as_slice(&self) -> &[T] {
        unsafe { std::slice::from_raw_parts(self.ptr, (self.n as usize)) }
    }
    #[inline(always)]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        self.unshare();
        self.unpack_all();
        unsafe { std::slice::from_raw_parts_mut(self.ptr, (self.n as usize)) }
    }
    /// Large storage (buffer object or the owner itself in the large-object
    /// space) gets card marking: barriers name the slot, not the owner.
    #[inline(always)]
    fn card_target(&self) -> Option<*mut Header> {
        let o = self.owner_ptr();
        let t = if self.is_inline() {
            o
        } else if self.ptr.is_null() {
            return None;
        } else {
            unsafe { (self.ptr as *mut u8).sub(self.data_off()) as *mut Header }
        };
        if unsafe { (*t).flags } & jdruby_gc::GC_LARGE != 0 { Some(t) } else { None }
    }
    /// yj11 packed strategies (Arrays): drop the packed bits `x` does not fit.
    #[inline(always)]
    fn unpack_for(&self, v: Value) {
        let f = unsafe { (*self.owner_ptr()).flags };
        if f & ARY_PACKED != 0 {
            let keep = if v.is_fixnum() { ARY_PACK_FIX } else if v.is_flonum() { ARY_PACK_FLO } else { 0 };
            let drop = f & ARY_PACKED & !keep;
            if drop != 0 {
                jdruby_gc::fl_clear(self.owner(), drop);
            }
        }
    }
    /// yj11: arbitrary stores follow: the Array becomes GENERIC (for good).
    #[inline(always)]
    pub fn unpack_all(&self) {
        if T::IS_VALUE && (unsafe { (*self.owner_ptr()).flags }) & ARY_PACKED != 0 {
            jdruby_gc::fl_clear(self.owner(), ARY_PACKED);
        }
    }
    /// yj11: the packed bits of the owner (0 = GENERIC).
    #[inline(always)]
    pub fn packed(&self) -> u64 {
        if T::IS_VALUE { (unsafe { (*self.owner_ptr()).flags }) & ARY_PACKED } else { 0 }
    }
    /// `self[i] = x` with its barrier; keeps a packed strategy `x` fits.
    #[inline(always)]
    pub fn set_at(&mut self, i: usize, x: T) {
        assert!(i < self.n as usize);
        self.unshare();
        unsafe { *self.ptr.add(i) = x };
        self.barrier_at(i, x);
    }
    /// Barrier for a store of `x` at element `i`.
    #[inline(always)]
    fn barrier_at(&self, i: usize, x: T) {
        if T::IS_VALUE {
            let v: Value = unsafe { std::mem::transmute_copy(&x) };
            self.unpack_for(v);
            if !v.is_heap() {
                return;
            }
            match self.card_target() {
                Some(t) => unsafe { jdruby_gc::write_barrier_slot(t, self.ptr.add(i) as *const Value, v) },
                None => wb(self.owner(), v),
            }
        }
    }
    /// Elements `[i, i + n)` were written without barriers.
    #[inline(always)]
    fn barrier_range(&self, i: usize, n: usize) {
        // yj11: a packed owner keeps the strategy the stored elements fit
        if T::IS_VALUE && self.packed() != 0 {
            let vs: &[Value] = unsafe { std::slice::from_raw_parts(self.ptr.add(i) as *const Value, n) };
            for &x in vs {
                self.unpack_for(x);
                if self.packed() == 0 {
                    break;
                }
            }
        }
        self.barrier_range_keep(i, n);
    }
    /// Same elements moved (growth, compaction): packing stays valid.
    #[inline(always)]
    fn barrier_range_keep(&self, i: usize, n: usize) {
        if T::IS_VALUE && n != 0 {
            match self.card_target() {
                Some(t) => unsafe { jdruby_gc::remember_slots(t, self.ptr.add(i) as *const Value, n) },
                None => remember_obj(self.owner()),
            }
        }
    }
    #[inline(always)]
    fn barrier_all(&self) {
        self.barrier_range(0, self.n as usize);
    }
    /// Barrier for raw stores into element `i` (e.g. through `DerefMut`).
    #[inline(always)]
    pub fn set_barrier(&self, i: usize, x: T) {
        self.barrier_at(i, x);
    }
    /// Move the elements into storage for at least `need` elements.
    #[cold]
    #[inline(never)]
    fn grow_exact(&mut self, need: usize) {
        // a large buffer grows in place when JDGC reserved room for it (no
        // copy, no old + new double footprint; same address, age and cards)
        let front = self.front();
        let shared = self.is_shared();
        if shared {
            // other owners read this buffer: copy, never extend or retire it
        } else if let Some(cur) = self.buffer() {
            let bytes = (BUF_DATA_OFFSET + (front + need + T::EXTRA) * std::mem::size_of::<T>() + 7) & !7;
            if front + need < u32::MAX as usize && unsafe { jdruby_gc::grow_large(cur.as_ptr(), bytes) } {
                unsafe { *((cur.as_ptr() as *mut u8).add(16) as *mut u64) = (front + need) as u64 };
                self.cap = need as u32;
                return;
            }
            // gcx2 try_extend: the newest object of this thread grows in
            // place (append loops: no copy, no dead buffer). old_bytes is
            // exactly the size it was allocated with (cap word = total).
            let total = unsafe { *((cur.as_ptr() as *mut u8).add(16) as *const u64) } as usize;
            let old_bytes = (BUF_DATA_OFFSET + (total + T::EXTRA) * std::mem::size_of::<T>() + 7) & !7;
            if front + need < u32::MAX as usize && total == front + self.cap as usize && unsafe { jdruby_gc::try_extend(cur.as_ptr(), old_bytes, bytes) } {
                unsafe { *((cur.as_ptr() as *mut u8).add(16) as *mut u64) = (front + need) as u64 };
                self.cap = need as u32;
                return;
            }
        } else if self.is_inline() && need < u32::MAX as usize {
            // yj8: inline storage of the newest owner grows in place too
            let old_bytes = owner_size::<T>(self.cap as usize + T::EXTRA);
            let new_bytes = owner_size::<T>(need + T::EXTRA);
            if new_bytes < 4096 && unsafe { jdruby_gc::try_extend(self.owner_ptr(), old_bytes, new_bytes) } {
                self.cap = need as u32;
                return;
            }
        }
        let newp: *mut T = {
            assert!(need < u32::MAX as usize, "jdruby: Array/String too large");
            let bytes = (BUF_DATA_OFFSET + (need + T::EXTRA) * std::mem::size_of::<T>() + 7) & !7;
            let b = unsafe { jdruby_gc::alloc(bytes, Kind::Internal as u64 | (T::SUB << jdruby_abi::FL_KIND_SHIFT), Value::FALSE) };
            unsafe {
                *((b as *mut u8).add(16) as *mut u64) = need as u64;
                (b as *mut u8).add(BUF_DATA_OFFSET) as *mut T
            }
        };
        let old = if shared { None } else { self.buffer() };
        if newp != self.ptr {
            // `alloc` may have collected: self.ptr/len are still current.
            // (yj9: a shared owner (cap 0) can grow to less than its length:
            // set_slice of a shorter content; keep only what fits)
            let keep = (self.n as usize).min(need);
            unsafe { std::ptr::copy(self.ptr, newp, keep) };
            self.n = keep as u32;
            self.ptr = newp;
        }
        self.cap = need as u32;
        self.term();
        // (deque) the old buffer's cards are not at the same slot offsets
        self.install_buffer(if front != 0 { None } else { old });
        // the owner was the only holder of the previous buffer
        if let Some(o) = old {
            unsafe { jdruby_gc::retire_buffer(o.as_ptr()) };
        }
    }
    fn install_buffer(&mut self, old: Option<Value>) {
        if let Some(b) = self.buffer() {
            if T::IS_VALUE {
                // large buffer of an old owner: born old, cards carried over
                let o = old.map_or(std::ptr::null_mut(), |o| o.as_ptr());
                if unsafe { jdruby_gc::adopt_buffer(self.owner_ptr(), b.as_ptr(), o, self.n as usize) } {
                    return;
                }
            }
            wb(self.owner(), b);
        }
        self.barrier_range_keep(0, self.n as usize);
    }
    #[inline]
    pub fn reserve(&mut self, add: usize) {
        let need = (self.n as usize) + add;
        if need > self.cap as usize {
            // deque: reuse the dead front when it is at least the live part
            // (amortised O(1) push+shift, buffer <= 2x live)
            if T::IS_VALUE && !self.is_inline() && self.front() >= self.n as usize && need <= self.cap as usize + self.front() {
                self.compact_front();
                return;
            }
            let min = if T::IS_VALUE { 4 } else { 24 };
            // (1.5x from 1 MiB on was tried by rt16: array_ops peak RSS
            // +10 MB and more sys time, hash_ops unchanged; not used)
            // (al3 tried 4x growth from 64 B below 1 KiB for Strings: Rails
            // -73 INT_SBUF objects but +49 KB allocated per request, and big
            // append loops grew in place less often; not used)
            self.grow_exact(need.max(self.cap as usize * 2).max(min));
        }
    }
    pub fn reserve_exact(&mut self, add: usize) {
        let need = (self.n as usize) + add;
        if need > self.cap as usize {
            self.grow_exact(need);
        }
    }
    pub fn shrink_to_fit(&mut self) {}
    #[inline]
    pub fn push(&mut self, x: T) {
        // (>=: a shared owner has cap 0 below its length)
        if (self.n as usize) >= self.cap as usize {
            self.reserve(1);
        }
        let i = self.n as usize;
        unsafe { *self.ptr.add(i) = x };
        self.n += 1;
        self.term();
        self.barrier_at(i, x);
    }
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if (self.n as usize) == 0 {
            return None;
        }
        self.n -= (1) as u32;
        let x = unsafe { *self.ptr.add(self.n as usize) };
        self.term();
        Some(x)
    }
    pub fn truncate(&mut self, n: usize) {
        if n < (self.n as usize) {
            self.n = (n) as u32;
            self.term();
        }
    }
    pub fn clear(&mut self) {
        self.n = (0) as u32;
        self.term();
    }
    /// Sets the length; elements `old_len..n` must have been written.
    pub unsafe fn set_len(&mut self, n: usize) {
        self.n = (n) as u32;
        self.term();
    }
    pub fn insert(&mut self, i: usize, x: T) {
        assert!(i <= (self.n as usize), "insertion index (is {i}) should be <= len (is {})", (self.n as usize));
        self.unshare();
        self.reserve(1);
        unsafe {
            std::ptr::copy(self.ptr.add(i), self.ptr.add(i + 1), (self.n as usize) - i);
            *self.ptr.add(i) = x;
        }
        self.n += (1) as u32;
        self.term();
        // the elements after `i` moved: they may now sit in clean cards
        self.barrier_range(i, self.n as usize - i);
    }
    pub fn remove(&mut self, i: usize) -> T {
        assert!(i < (self.n as usize), "removal index (is {i}) should be < len (is {})", (self.n as usize));
        if i == 0 && self.is_shared() {
            let x = unsafe { *self.ptr };
            self.skip_shared_front(1);
            return x;
        }
        self.unshare();
        if i == 0 && T::IS_VALUE && self.n > 1 && !self.is_inline() && !self.ptr.is_null() && deque_on() {
            let x = unsafe { *self.ptr };
            self.advance_front(1);
            return x;
        }
        unsafe {
            let x = *self.ptr.add(i);
            std::ptr::copy(self.ptr.add(i + 1), self.ptr.add(i), (self.n as usize) - i - 1);
            self.n -= (1) as u32;
            self.barrier_range(i, self.n as usize - i);
            self.term();
            x
        }
    }
    /// Shared owner: drops the first `k` elements (no store, O(1)).
    fn skip_shared_front(&mut self, k: usize) {
        let off = self.shared_off() + k * std::mem::size_of::<T>();
        unsafe {
            *(self.inline_ptr() as *mut u64) = off as u64;
            self.ptr = self.ptr.add(k);
        }
        self.n -= k as u32;
    }
    pub fn swap_remove(&mut self, i: usize) -> T {
        self.unshare();
        let x = self[i];
        let last = (self.n as usize) - 1;
        let y = unsafe { *self.ptr.add(last) };
        unsafe { *self.ptr.add(i) = y };
        self.n = (last) as u32;
        self.term();
        if i < last {
            self.barrier_at(i, y);
        }
        x
    }
    pub fn extend_from_slice(&mut self, s: &[T]) {
        // `s` may point into our own storage: copy before growing
        if (self.n as usize) + s.len() > self.cap as usize {
            let tmp = s.to_vec();
            self.reserve(tmp.len());
            return self.extend_from_slice(&tmp);
        }
        let at = self.n as usize;
        unsafe { std::ptr::copy(s.as_ptr(), self.ptr.add(at), s.len()) };
        self.n += (s.len()) as u32;
        self.barrier_range(at, s.len());
        self.term();
    }
    pub fn append(&mut self, o: &mut Vec<T>) {
        self.extend_from_slice(o);
        o.clear();
    }
    pub fn resize(&mut self, n: usize, x: T) {
        if n <= (self.n as usize) {
            self.n = (n) as u32;
            self.term();
            return;
        }
        self.reserve(n - (self.n as usize));
        let at = self.n as usize;
        for i in at..n {
            unsafe { *self.ptr.add(i) = x };
        }
        self.n = (n) as u32;
        self.barrier_range(at, n - at);
        self.term();
    }
    /// Replace all elements by `s`.
    pub fn set_slice(&mut self, s: &[T]) {
        if s.len() > self.cap as usize {
            // Keep `n` while growing: the allocation may collect, and the
            // current elements must stay traced through this buffer (`tmp`
            // lives in the Rust heap, which JDGC does not scan). Setting n=0
            // here freed them under stress (Array#unshift / splice).
            let tmp = s.to_vec();
            self.grow_exact(tmp.len());
            return self.set_slice(&tmp);
        }
        unsafe { std::ptr::copy(s.as_ptr(), self.ptr, s.len()) };
        self.n = (s.len()) as u32;
        self.barrier_all();
        self.term();
    }
    /// Copy of the elements as a Rust Vec (same as `Vec::clone`). Inside a
    /// builtin the copied Values are rooted until it returns (`root_snapshot`).
    #[allow(clippy::should_implement_trait)]
    pub fn clone(&self) -> Vec<T> {
        let v = self.as_slice().to_vec();
        root_snapshot(&v);
        v
    }
    /// Same as `clone` (shadows the slice method reached through `Deref`, so
    /// `ary(x).to_vec()` snapshots are rooted inside builtins too).
    pub fn to_vec(&self) -> Vec<T> {
        self.clone()
    }
    pub fn split_off(&mut self, at: usize) -> Vec<T> {
        let v = self[at..].to_vec();
        root_snapshot(&v);
        self.n = (at) as u32;
        self.term();
        v
    }
    fn range(&self, r: impl RangeBounds<usize>) -> (usize, usize) {
        let s = match r.start_bound() {
            Bound::Included(&s) => s,
            Bound::Excluded(&s) => s + 1,
            Bound::Unbounded => 0,
        };
        let e = match r.end_bound() {
            Bound::Included(&e) => e + 1,
            Bound::Excluded(&e) => e,
            Bound::Unbounded => (self.n as usize),
        };
        assert!(s <= e && e <= (self.n as usize), "range {s}..{e} out of bounds (len {})", (self.n as usize));
        (s, e)
    }
    /// Removes the range and returns the removed elements (eagerly).
    pub fn drain(&mut self, r: impl RangeBounds<usize>) -> std::vec::IntoIter<T> {
        let (s, e) = self.range(r);
        let out = self[s..e].to_vec();
        root_snapshot(&out);
        if s == 0 && self.is_shared() {
            self.skip_shared_front(e);
            return out.into_iter();
        }
        self.unshare();
        if s == 0 && e > 0 && e < self.n as usize && T::IS_VALUE && !self.is_inline() && !self.ptr.is_null() && deque_on() {
            self.advance_front(e);
            return out.into_iter();
        }
        unsafe { std::ptr::copy(self.ptr.add(e), self.ptr.add(s), (self.n as usize) - e) };
        self.n -= (e - s) as u32;
        self.barrier_range(s, self.n as usize - s);
        self.term();
        out.into_iter()
    }
    /// Replaces the range by `with`; returns the removed elements (eagerly).
    pub fn splice<I: IntoIterator<Item = T>>(&mut self, r: impl RangeBounds<usize>, with: I) -> std::vec::IntoIter<T> {
        let (s, e) = self.range(r);
        let ins: Vec<T> = with.into_iter().collect();
        if !splice_inplace_on() {
            let mut v = self.clone();
            let out: Vec<T> = v.splice(s..e, ins).collect();
            self.set_slice(&v);
            return out.into_iter();
        }
        // yj10: in place (no copy of the whole array/string, no temporary
        // of its size): the tail moves once by the size difference
        root_snapshot(&ins);
        let out = self.as_slice()[s..e].to_vec();
        root_snapshot(&out);
        let (k, d) = (ins.len(), e - s);
        if k == 0 && d == 0 {
            return out.into_iter();
        }
        if s == 0 && d == 0 && self.prepend(&ins) {
            return out.into_iter();
        }
        self.unshare();
        if k > d {
            // may collect or move the buffer: `ins`/`out` are rooted, the
            // indices are relative to `ptr`
            self.reserve(k - d);
        }
        let n = self.n as usize;
        unsafe {
            if k != d {
                std::ptr::copy(self.ptr.add(e), self.ptr.add(s + k), n - e);
            }
            std::ptr::copy_nonoverlapping(ins.as_ptr(), self.ptr.add(s), k);
        }
        self.n = (n - d + k) as u32;
        self.barrier_range(s, self.n as usize - s);
        self.term();
        out.into_iter()
    }
    pub fn retain(&mut self, mut f: impl FnMut(&T) -> bool) {
        self.unshare();
        let mut j = 0;
        for i in 0..(self.n as usize) {
            let x = unsafe { *self.ptr.add(i) };
            if f(&x) {
                unsafe { *self.ptr.add(j) = x };
                j += 1;
            }
        }
        self.n = (j) as u32;
        self.barrier_all();
        self.term();
    }
    pub fn retain_mut(&mut self, mut f: impl FnMut(&mut T) -> bool) {
        self.unshare();
        let mut j = 0;
        for i in 0..(self.n as usize) {
            let mut x = unsafe { *self.ptr.add(i) };
            if f(&mut x) {
                unsafe { *self.ptr.add(j) = x };
                j += 1;
            }
        }
        self.n = (j) as u32;
        self.barrier_all();
        self.term();
    }
    pub fn dedup_by(&mut self, mut same: impl FnMut(&mut T, &mut T) -> bool) {
        let mut v = self.clone();
        v.dedup_by(|a, b| same(a, b));
        self.set_slice(&v);
    }
    pub fn dedup(&mut self)
    where
        T: PartialEq,
    {
        self.dedup_by(|a, b| a == b)
    }
    pub fn extend<I: IntoIterator<Item = T>>(&mut self, it: I) {
        for x in it {
            self.push(x);
        }
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.unshare();
        self.barrier_all();
        self.as_mut_slice().iter_mut()
    }
}

impl<T: Elem> Deref for GcVec<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T: Elem> DerefMut for GcVec<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T] {
        // raw element stores follow (`a[i] = x`, swap, sort...): remember
        // the owner here, so plain reads through `ary()` never dirty it
        self.unshare();
        if T::IS_VALUE {
            remember_obj(self.owner());
        }
        self.as_mut_slice()
    }
}
impl<T: Elem> AsRef<[T]> for GcVec<T> {
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<'a, T: Elem> IntoIterator for &'a GcVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}
impl<'a, T: Elem> IntoIterator for &'a mut GcVec<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
impl<T: Elem + PartialEq> PartialEq for GcVec<T> {
    fn eq(&self, o: &Self) -> bool {
        self.as_slice() == o.as_slice()
    }
}
impl<T: Elem + PartialEq> PartialEq<[T]> for GcVec<T> {
    fn eq(&self, o: &[T]) -> bool {
        self.as_slice() == o
    }
}
impl<T: Elem + PartialEq> PartialEq<&[T]> for GcVec<T> {
    fn eq(&self, o: &&[T]) -> bool {
        self.as_slice() == *o
    }
}
impl<T: Elem + PartialEq, const N: usize> PartialEq<[T; N]> for GcVec<T> {
    fn eq(&self, o: &[T; N]) -> bool {
        self.as_slice() == o
    }
}
impl<T: Elem + PartialEq, const N: usize> PartialEq<&[T; N]> for GcVec<T> {
    fn eq(&self, o: &&[T; N]) -> bool {
        self.as_slice() == *o
    }
}
impl<T: Elem + PartialEq> PartialEq<Vec<T>> for GcVec<T> {
    fn eq(&self, o: &Vec<T>) -> bool {
        self.as_slice() == o.as_slice()
    }
}
impl<T: Elem + PartialEq> PartialEq<GcVec<T>> for Vec<T> {
    fn eq(&self, o: &GcVec<T>) -> bool {
        self.as_slice() == o.as_slice()
    }
}
impl<T: Elem + PartialEq> PartialEq<GcVec<T>> for [T] {
    fn eq(&self, o: &GcVec<T>) -> bool {
        self == o.as_slice()
    }
}
impl<T: Elem + PartialEq> PartialEq<GcVec<T>> for &[T] {
    fn eq(&self, o: &GcVec<T>) -> bool {
        *self == o.as_slice()
    }
}
impl<T: Elem + PartialEq> PartialEq<&mut GcVec<T>> for Vec<T> {
    fn eq(&self, o: &&mut GcVec<T>) -> bool {
        self.as_slice() == o.as_slice()
    }
}
impl<T: Elem + std::fmt::Debug> std::fmt::Debug for GcVec<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_slice().fmt(f)
    }
}
impl std::io::Write for GcVec<u8> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl GcVec<u8> {
    /// `String` copy (lossy).
    pub fn to_lossy(&self) -> String {
        String::from_utf8_lossy(self.as_slice()).into_owned()
    }
}
