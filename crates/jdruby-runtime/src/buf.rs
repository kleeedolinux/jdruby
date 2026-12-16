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

pub trait Elem: Copy + 'static {
    const SUB: u64;
    const IS_VALUE: bool;
    fn zero() -> Self;
}
impl Elem for Value {
    const SUB: u64 = INT_ABUF;
    const IS_VALUE: bool = true;
    fn zero() -> Self {
        Value::NIL
    }
}
impl Elem for u8 {
    const SUB: u64 = INT_SBUF;
    const IS_VALUE: bool = false;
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
    /// The buffer object holding the elements, if not inline.
    #[inline(always)]
    pub fn buffer(&self) -> Option<Value> {
        if self.is_inline() || self.ptr.is_null() {
            None
        } else {
            Some(unsafe { Value::from_ptr((self.ptr as *mut u8).sub(BUF_DATA_OFFSET) as *mut Header) })
        }
    }
    /// Trace hook part of the owner: the buffer (through the data pointer,
    /// so an evacuated buffer updates it) and, for Values, the elements.
    pub(crate) unsafe fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        if !self.is_inline() && !self.ptr.is_null() {
            v.visit_derived(&mut self.ptr as *mut *mut T as *mut usize, BUF_DATA_OFFSET);
        }
        if T::IS_VALUE {
            v.visit_slice(self.ptr as *mut Value, self.n as usize);
        }
    }
    /// The owner was copied from `old` (evacuation): rebase inline storage.
    pub(crate) unsafe fn moved_from(&mut self, old: *mut Header) {
        let old_inline = (old as *mut u8).add(GCVEC_INLINE_OFFSET) as *mut T;
        if self.ptr == old_inline {
            self.ptr = self.inline_ptr();
        }
    }
    /// Initialise freshly allocated (zeroed) storage with `icap` inline slots.
    #[inline(always)]
    pub unsafe fn init(&mut self, icap: usize) {
        self.ptr = self.inline_ptr();
        self.n = (0) as u32;
        self.cap = icap as u32;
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
    /// Raw element pointer (valid until the next growth). Remembers the
    /// owner: stores through it are unbarriered.
    #[inline(always)]
    pub fn as_mut_ptr_raw(&mut self) -> *mut T {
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
            unsafe { (self.ptr as *mut u8).sub(BUF_DATA_OFFSET) as *mut Header }
        };
        if unsafe { (*t).flags } & jdruby_gc::GC_LARGE != 0 { Some(t) } else { None }
    }
    /// Barrier for a store of `x` at element `i`.
    #[inline(always)]
    fn barrier_at(&self, i: usize, x: T) {
        if T::IS_VALUE {
            let v: Value = unsafe { std::mem::transmute_copy(&x) };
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
        if let Some(cur) = self.buffer() {
            let bytes = (BUF_DATA_OFFSET + need * std::mem::size_of::<T>() + 7) & !7;
            if need < u32::MAX as usize && unsafe { jdruby_gc::grow_large(cur.as_ptr(), bytes) } {
                unsafe { *((cur.as_ptr() as *mut u8).add(16) as *mut u64) = need as u64 };
                self.cap = need as u32;
                return;
            }
        }
        let newp: *mut T = {
            assert!(need < u32::MAX as usize, "jdruby: Array/String too large");
            let bytes = (BUF_DATA_OFFSET + need * std::mem::size_of::<T>() + 7) & !7;
            let b = unsafe { jdruby_gc::alloc(bytes, Kind::Internal as u64 | (T::SUB << jdruby_abi::FL_KIND_SHIFT), Value::FALSE) };
            unsafe {
                *((b as *mut u8).add(16) as *mut u64) = need as u64;
                (b as *mut u8).add(BUF_DATA_OFFSET) as *mut T
            }
        };
        let old = self.buffer();
        if newp != self.ptr {
            // `alloc` may have collected: self.ptr/len are still current
            unsafe { std::ptr::copy(self.ptr, newp, (self.n as usize) as usize) };
            self.ptr = newp;
        }
        self.cap = need as u32;
        self.install_buffer(old);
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
        self.barrier_all();
    }
    #[inline]
    pub fn reserve(&mut self, add: usize) {
        let need = (self.n as usize) + add;
        if need > self.cap as usize {
            let min = if T::IS_VALUE { 4 } else { 24 };
            // (1.5x from 1 MiB on was tried by rt16: array_ops peak RSS
            // +10 MB and more sys time, hash_ops unchanged; not used)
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
        if (self.n as usize) == self.cap as usize {
            self.reserve(1);
        }
        let i = self.n as usize;
        unsafe { *self.ptr.add(i) = x };
        self.n += 1;
        self.barrier_at(i, x);
    }
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if (self.n as usize) == 0 {
            return None;
        }
        self.n -= (1) as u32;
        Some(unsafe { *self.ptr.add((self.n as usize)) })
    }
    pub fn truncate(&mut self, n: usize) {
        if n < (self.n as usize) {
            self.n = (n) as u32;
        }
    }
    pub fn clear(&mut self) {
        self.n = (0) as u32;
    }
    /// Sets the length; elements `old_len..n` must have been written.
    pub unsafe fn set_len(&mut self, n: usize) {
        self.n = (n) as u32;
    }
    pub fn insert(&mut self, i: usize, x: T) {
        assert!(i <= (self.n as usize), "insertion index (is {i}) should be <= len (is {})", (self.n as usize));
        self.reserve(1);
        unsafe {
            std::ptr::copy(self.ptr.add(i), self.ptr.add(i + 1), (self.n as usize) - i);
            *self.ptr.add(i) = x;
        }
        self.n += (1) as u32;
        // the elements after `i` moved: they may now sit in clean cards
        self.barrier_range(i, self.n as usize - i);
    }
    pub fn remove(&mut self, i: usize) -> T {
        assert!(i < (self.n as usize), "removal index (is {i}) should be < len (is {})", (self.n as usize));
        unsafe {
            let x = *self.ptr.add(i);
            std::ptr::copy(self.ptr.add(i + 1), self.ptr.add(i), (self.n as usize) - i - 1);
            self.n -= (1) as u32;
            self.barrier_range(i, self.n as usize - i);
            x
        }
    }
    pub fn swap_remove(&mut self, i: usize) -> T {
        let x = self[i];
        let last = (self.n as usize) - 1;
        let y = unsafe { *self.ptr.add(last) };
        unsafe { *self.ptr.add(i) = y };
        self.n = (last) as u32;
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
    }
    pub fn append(&mut self, o: &mut Vec<T>) {
        self.extend_from_slice(o);
        o.clear();
    }
    pub fn resize(&mut self, n: usize, x: T) {
        if n <= (self.n as usize) {
            self.n = (n) as u32;
            return;
        }
        self.reserve(n - (self.n as usize));
        let at = self.n as usize;
        for i in at..n {
            unsafe { *self.ptr.add(i) = x };
        }
        self.n = (n) as u32;
        self.barrier_range(at, n - at);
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
        unsafe { std::ptr::copy(self.ptr.add(e), self.ptr.add(s), (self.n as usize) - e) };
        self.n -= (e - s) as u32;
        self.barrier_range(s, self.n as usize - s);
        out.into_iter()
    }
    /// Replaces the range by `with`; returns the removed elements (eagerly).
    pub fn splice<I: IntoIterator<Item = T>>(&mut self, r: impl RangeBounds<usize>, with: I) -> std::vec::IntoIter<T> {
        let (s, e) = self.range(r);
        let ins: Vec<T> = with.into_iter().collect();
        let mut v = self.clone();
        let out: Vec<T> = v.splice(s..e, ins).collect();
        self.set_slice(&v);
        out.into_iter()
    }
    pub fn retain(&mut self, mut f: impl FnMut(&T) -> bool) {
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
    }
    pub fn retain_mut(&mut self, mut f: impl FnMut(&mut T) -> bool) {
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
