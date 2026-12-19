//! Insertion-ordered hash table behind `Hash`, with Ruby `hash`/`eql?` key
//! semantics, default values/procs and `compare_by_identity`.
use crate::fx::{hash_bytes, mix};
use crate::*;
use jdruby_gc::Visitor;
use jdruby_abi::{Header, Kind};
use crate::obj::{INT_HBUF, INT_HIDX};

/// One table slot. `key`/`val` are the first two words (traced precisely
/// as pairs, see `Visitor::visit_pairs`); a deleted slot has key `UNDEF`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Entry {
    pub key: Value,
    pub val: Value,
    /// low 32 bits of the key hash
    hash: u32,
    next: u32,
}
const NONE: u32 = u32::MAX;
const ENTRY_WORDS: usize = std::mem::size_of::<Entry>() / 8;
const _: () = assert!(std::mem::size_of::<Entry>() == 24);
/// Entries stored inside the Hash object itself (see `hash_with_capacity`).
#[inline(always)]
pub fn hash_inline_max() -> usize {
    small()
}

/// Storage of a Hash, all inside the GC heap (no malloc, no finalizer):
///
/// * entries: a buffer object (`Kind::Internal`/`INT_HBUF`, header + `cap:
///   u64`, `cap` Entries at +24), owned by the Hash, which marks it and
///   traces the key/val words of its first `n` entries. Big buffers are large
///   objects with card marking: stores barrier the slot (`entry_barrier`),
///   growth of an old table carries the cards over (`adopt_buffer`).
/// * index (tables with more than `SMALL` entries): a bucket array object
///   (`INT_HIDX`, header + `nb: u64`, `nb` u32 entry indices at +24, `nb` a
///   power of two, at least twice the entry capacity); chains link entries
///   through `Entry::next`, newest first, and mix hashes (lookups compare
///   `Entry::hash`). Small tables are scanned linearly.
///
/// Every allocation can collect: fields are consistent before each one, and
/// a new buffer is installed (and barriered) right after it is filled.
pub struct HashData {
    ent: *mut Entry,
    n: u32,
    cap: u32,
    idx: *mut u32,
    mask: u32,
    pub iter_lev: u32,
    pub live: usize,
    pub default: Value,
    pub default_proc: Value,
    pub cmp_id: bool,
}
/// Offset of `HashData` in its owner (`RHash`).
pub(crate) const HD_OFFSET: usize = jdruby_abi::OBJ_BASE_SIZE;
const BUF_DATA: usize = 24;

/// Diagnostics (crash1, `JDRUBY_GC_WATCH`): the Hash whose entry buffers the
/// GC follows (`hash_watch`).
static WATCH_OWNER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn hash_watch(h: Value) {
    WATCH_OWNER.store(h.0 as usize, std::sync::atomic::Ordering::Relaxed);
}

impl HashData {
    pub fn new() -> Self {
        HashData {
            ent: std::ptr::null_mut(),
            n: 0,
            cap: 0,
            idx: std::ptr::null_mut(),
            mask: 0,
            iter_lev: 0,
            live: 0,
            default: Value::NIL,
            default_proc: Value::NIL,
            cmp_id: false,
        }
    }
    #[inline(always)]
    fn owner(&self) -> *mut Header {
        unsafe { (self as *const Self as *mut u8).sub(HD_OFFSET) as *mut Header }
    }
    #[inline(always)]
    pub fn entries(&self) -> &[Entry] {
        if self.ent.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(self.ent, self.n as usize) } }
    }
    #[inline(always)]
    fn entries_mut(&mut self) -> &mut [Entry] {
        if self.ent.is_null() { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(self.ent, self.n as usize) } }
    }
    #[inline(always)]
    fn len(&self) -> usize {
        self.n as usize
    }
    /// Inline entry storage right after the `HashData` (objects allocated
    /// with `hash_with_capacity`); `ent == inline_ptr()` <=> inline.
    #[inline(always)]
    fn inline_ptr(&self) -> *mut Entry {
        unsafe { (self as *const Self as *mut u8).add(std::mem::size_of::<HashData>()) as *mut Entry }
    }
    /// Point at `icap` inline entries (fresh object only).
    pub(crate) unsafe fn init_inline(&mut self, icap: usize) {
        if icap != 0 {
            self.ent = self.inline_ptr();
            self.cap = icap as u32;
        }
    }
    #[inline(always)]
    fn ent_buf(&self) -> *mut Header {
        if self.ent.is_null() || self.ent == self.inline_ptr() { std::ptr::null_mut() } else { unsafe { (self.ent as *mut u8).sub(BUF_DATA) as *mut Header } }
    }
    /// Diagnostics (obj.rs `describe_obj`): (entry buffer address, its header flags, capacity); 0s when inline/none.
    pub(crate) fn buf_info(&self) -> (usize, u64, u32) {
        let b = self.ent_buf();
        if b.is_null() { (0, 0, self.cap) } else { (b as usize, unsafe { (*b).flags & 0xffff }, self.cap) }
    }
    #[inline(always)]
    fn idx_buf(&self) -> *mut Header {
        if self.idx.is_null() { std::ptr::null_mut() } else { unsafe { (self.idx as *mut u8).sub(BUF_DATA) as *mut Header } }
    }
    /// Keys hashed by address (identity) are pinned when hashed
    /// (`key_hash`), so moving entries never changes a stored hash.
    pub(crate) fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.default);
        v.visit_slot(&mut self.default_proc);
        unsafe {
            if !self.ent_buf().is_null() {
                v.visit_derived(&mut self.ent as *mut *mut Entry as *mut usize, BUF_DATA);
            }
            if !self.ent.is_null() {
                v.visit_pairs(self.ent as *mut Value, self.n as usize, ENTRY_WORDS);
            }
            if !self.idx.is_null() {
                v.visit_derived(&mut self.idx as *mut *mut u32 as *mut usize, BUF_DATA);
            }
        }
    }
    /// The owner was copied from `old` (evacuation): rebase inline entries.
    pub(crate) unsafe fn moved_from(&mut self, old: *mut Header) {
        let old_inline = (old as *mut u8).add(HD_OFFSET + std::mem::size_of::<HashData>()) as *mut Entry;
        if !self.ent.is_null() && self.ent == old_inline {
            self.ent = self.inline_ptr();
        }
    }
    /// Barrier after storing heap value `x` into word `w` (0 key, 1 val) of entry `i`.
    #[inline(always)]
    fn entry_barrier(&self, i: usize, w: usize, x: Value) {
        if !x.is_heap() {
            return;
        }
        let b = self.ent_buf();
        unsafe {
            if !b.is_null() && (*b).flags & jdruby_gc::GC_LARGE != 0 {
                jdruby_gc::write_barrier_slot(b, (self.ent.add(i) as *const Value).add(w), x);
            } else {
                jdruby_gc::write_barrier(self.owner(), x);
            }
        }
    }
    /// Move the entries into a buffer for `cap` entries (`cap >= n`).
    #[cold]
    fn regrow(&mut self, cap: usize) {
        assert!(cap < u32::MAX as usize / 2, "jdruby: Hash too large");
        let bytes = BUF_DATA + cap * std::mem::size_of::<Entry>();
        // a large entry buffer grows in place when JDGC reserved room for it
        // (no copy, no old + new double footprint; same address and cards)
        let cur = self.ent_buf();
        if !cur.is_null() && unsafe { jdruby_gc::grow_large(cur, bytes) } {
            unsafe { *((cur as *mut u8).add(16) as *mut u64) = cap as u64 };
            self.cap = cap as u32;
            return;
        }
        // gcx2 try_extend (yj8 wiring): the newest object of this thread grows
        // in place: the entry buffer, or the Hash itself for inline entries
        if !cur.is_null() {
            let old_bytes = BUF_DATA + self.cap as usize * std::mem::size_of::<Entry>();
            if unsafe { *((cur as *mut u8).add(16) as *const u64) } == self.cap as u64 && unsafe { jdruby_gc::try_extend(cur, old_bytes, bytes) } {
                unsafe { *((cur as *mut u8).add(16) as *mut u64) = cap as u64 };
                self.cap = cap as u32;
                return;
            }
        } else if !self.ent.is_null() && self.ent == self.inline_ptr() {
            let base = HD_OFFSET + std::mem::size_of::<HashData>();
            let old_bytes = base + self.cap as usize * std::mem::size_of::<Entry>();
            let new_bytes = base + cap * std::mem::size_of::<Entry>();
            if new_bytes < 4096 && unsafe { jdruby_gc::try_extend(self.owner(), old_bytes, new_bytes) } {
                self.cap = cap as u32;
                return;
            }
        }
        let b = unsafe { jdruby_gc::alloc(bytes, Kind::Internal as u64 | (INT_HBUF << jdruby_abi::FL_KIND_SHIFT), Value::FALSE) };
        let data = unsafe {
            *((b as *mut u8).add(16) as *mut u64) = cap as u64;
            (b as *mut u8).add(BUF_DATA) as *mut Entry
        };
        // `alloc` may have collected: ent/n are still current
        let n = self.n as usize;
        if n != 0 {
            unsafe { std::ptr::copy_nonoverlapping(self.ent, data, n) };
        }
        let old = self.ent_buf();
        self.ent = data;
        self.cap = cap as u32;
        if WATCH_OWNER.load(std::sync::atomic::Ordering::Relaxed) == self.owner() as usize {
            jdruby_gc::watch_set(b as usize);
        }
        unsafe {
            if !jdruby_gc::adopt_buffer(self.owner(), b, old, n * ENTRY_WORDS) {
                jdruby_gc::write_barrier(self.owner(), Value::from_ptr(b));
            }
            // the Hash was the only holder of its previous entry buffer
            jdruby_gc::retire_buffer(old);
        }
    }
    /// Bucket array with `nb` (power of two) buckets for the current entries.
    fn build_index(&mut self, nb: usize) {
        if !self.idx.is_null() && self.mask as usize + 1 == nb {
            // same size: rechain in place (the index holds no Values)
            let bk = self.idx;
            unsafe { std::slice::from_raw_parts_mut(bk, nb).fill(NONE) };
            let mask = self.mask;
            for (i, e) in self.entries_mut().iter_mut().enumerate() {
                let s = unsafe { &mut *bk.add((e.hash & mask) as usize) };
                e.next = *s;
                *s = i as u32;
            }
            return;
        }
        // a large index grows in place when JDGC reserved room: refill + rechain
        let cur = self.idx_buf();
        let ext = !cur.is_null() && unsafe { *((cur as *mut u8).add(16) as *const u64) } == self.mask as u64 + 1 && unsafe { jdruby_gc::try_extend(cur, BUF_DATA + (self.mask as usize + 1) * 4, BUF_DATA + nb * 4) };
        if ext || !cur.is_null() && unsafe { jdruby_gc::grow_large(cur, BUF_DATA + nb * 4) } {
            let bk = self.idx;
            unsafe {
                *((cur as *mut u8).add(16) as *mut u64) = nb as u64;
                std::slice::from_raw_parts_mut(bk, nb).fill(NONE);
            }
            let mask = (nb - 1) as u32;
            self.mask = mask;
            for (i, e) in self.entries_mut().iter_mut().enumerate() {
                let s = unsafe { &mut *bk.add((e.hash & mask) as usize) };
                e.next = *s;
                *s = i as u32;
            }
            return;
        }
        let b = unsafe { jdruby_gc::alloc(BUF_DATA + nb * 4, Kind::Internal as u64 | (INT_HIDX << jdruby_abi::FL_KIND_SHIFT), Value::FALSE) };
        let bk = unsafe {
            *((b as *mut u8).add(16) as *mut u64) = nb as u64;
            (b as *mut u8).add(BUF_DATA) as *mut u32
        };
        unsafe { std::slice::from_raw_parts_mut(bk, nb).fill(NONE) };
        let mask = (nb - 1) as u32;
        for (i, e) in self.entries_mut().iter_mut().enumerate() {
            let s = unsafe { &mut *bk.add((e.hash & mask) as usize) };
            e.next = *s;
            *s = i as u32;
        }
        let old = self.idx_buf();
        self.idx = bk;
        self.mask = mask;
        unsafe {
            // The index holds no Values: for an old owner a large index is
            // born old, so it does not keep the owner remembered (and its
            // whole table retraced) while it ages.
            if !jdruby_gc::adopt_buffer(self.owner(), b, std::ptr::null_mut(), 0) {
                jdruby_gc::write_barrier(self.owner(), Value::from_ptr(b));
            }
            jdruby_gc::retire_buffer(old);
        }
    }
    /// Make room for `add` more entries (exact when the table is empty).
    pub fn reserve(&mut self, add: usize) {
        let need = self.len() + add;
        if need > self.cap as usize {
            let c = if self.cap == 0 { need.max(1) } else { need.max(self.cap as usize * 2) };
            self.regrow(c);
        }
    }
    fn rebuild(&mut self) {
        let live: Vec<Entry> = self.entries().iter().filter(|e| !e.key.is_undef()).copied().collect();
        // compact in place: no allocation, the buffer stays valid
        self.idx = std::ptr::null_mut();
        self.mask = 0;
        self.n = 0;
        for (i, e) in live.iter().enumerate() {
            unsafe { *self.ent.add(i) = *e };
        }
        self.n = live.len() as u32;
        if !self.ent.is_null() {
            // moved slots may now sit in clean cards
            let b = self.ent_buf();
            unsafe {
                if !b.is_null() && (*b).flags & jdruby_gc::GC_LARGE != 0 {
                    jdruby_gc::remember_slots(b, self.ent as *const Value, self.len() * ENTRY_WORDS);
                } else {
                    jdruby_gc::remember(self.owner());
                }
            }
        }
        if self.len() > small() {
            self.build_index((self.cap as usize * 2).next_power_of_two());
        }
    }
    /// Appends an entry (no barrier: the caller barriers key and value).
    /// Small tables (up to `SMALL` entries) have no index: lookups scan the
    /// entries.
    fn push_raw(&mut self, k: Value, v: Value, h: u64) {
        if self.len() == self.cap as usize {
            let c = if self.cap == 0 { 4 } else { self.cap as usize * 2 };
            self.regrow(c);
        }
        let i = self.len();
        let mut next = NONE;
        if !self.idx.is_null() || i >= small() {
            // load factor <= 1/2 (obj1 tried <= 1: hash_ops peak -15 MB
            // but lookups +10% time from longer chains; not used)
            if self.idx.is_null() || (i + 1) * 2 > self.mask as usize + 1 {
                // entries are not in yet: index the existing ones
                self.build_index((self.cap as usize * 2).next_power_of_two().max(32));
            }
            let s = unsafe { &mut *self.idx.add((h as u32 & self.mask) as usize) };
            next = *s;
            *s = i as u32;
        }
        unsafe { *self.ent.add(i) = Entry { key: k, val: v, hash: h as u32, next } };
        self.n += 1;
    }
    /// First entry index of the chain for hash `hc` (newest first).
    #[inline]
    fn chain_head(&self, hc: u64) -> u32 {
        if self.idx.is_null() {
            // unindexed small table: newest matching entry first, like the chain
            match self.entries().iter().rposition(|e| e.hash == hc as u32) {
                Some(i) => i as u32,
                None => NONE,
            }
        } else {
            let mut i = unsafe { *self.idx.add((hc as u32 & self.mask) as usize) };
            while i != NONE && self.entries()[i as usize].hash != hc as u32 {
                i = self.entries()[i as usize].next;
            }
            i
        }
    }
    /// Next entry with the same hash after `i` (small tables: scan down).
    #[inline]
    fn chain_next(&self, i: u32, hc: u64) -> u32 {
        if self.idx.is_null() {
            match self.entries()[..i as usize].iter().rposition(|e| e.hash == hc as u32) {
                Some(j) => j as u32,
                None => NONE,
            }
        } else {
            let mut j = self.entries()[i as usize].next;
            while j != NONE && self.entries()[j as usize].hash != hc as u32 {
                j = self.entries()[j as usize].next;
            }
            j
        }
    }
}
/// al3: tables up to `small()` entries have no index (linear scan of the u32
/// hashes) and `dup`/`merge`/`with_capacity` copies up to it keep their
/// entries inside the object: Rails URL option hashes (9-16 entries) were 3
/// objects per copy (Hash + INT_HBUF + INT_HIDX: ~1.1k of 20.6k objects per
/// request). JDRUBY_HASH_SMALL=8: the old limit (any value 4..=32).
#[inline(always)]
pub(crate) fn small() -> usize {
    static V: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let v = V.load(std::sync::atomic::Ordering::Relaxed);
    if v != 0 {
        return v;
    }
    let v = std::env::var("JDRUBY_HASH_SMALL").ok().and_then(|s| s.parse::<usize>().ok()).map_or(16, |n| n.clamp(4, 32));
    V.store(v, std::sync::atomic::Ordering::Relaxed);
    v
}
impl Default for HashData {
    fn default() -> Self {
        Self::new()
    }
}

/// Is the method `name` of `v` still the identity-based builtin?
fn uses_identity(v: Value, name: Value) -> bool {
    match find_method(class_of(v), name) {
        Some(m) => {
            let m = rme(m);
            m.kind == MeKind::Builtin && m.owner == vm().c.kernel
        }
        None => true,
    }
}

thread_local! {
    static REC_HASH: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    static REC_HIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REC_EQL: std::cell::RefCell<Vec<(u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// A cycle through arrays and hashes makes the *outer* container recursive.
/// Unrolling the cycle any number of times must not change the hash of an
/// eql? object. Keep a single stack for both collection types.
pub fn recursive_hash(v: Value, f: impl FnOnce() -> R<u64>) -> R<u64> {
    if REC_HASH.with(|r| r.borrow().contains(&v.0)) {
        REC_HIT.with(|c| c.set(true));
        return Ok(mix(0x7265_6375_7273));
    }
    REC_HASH.with(|r| r.borrow_mut().push(v.0));
    let result = f();
    let outer = REC_HASH.with(|r| {
        let mut r = r.borrow_mut();
        r.pop();
        r.is_empty()
    });
    if outer && REC_HIT.with(|c| c.replace(false)) {
        return result.map(|_| mix(0x7265_6375_7273));
    }
    result
}

pub fn array_hash(th: &mut Thread, k: Value) -> R<u64> {
    recursive_hash(k, || {
        let n = rary(k).v.len();
        let mut h: u64 = 0x1234_5678 ^ n as u64;
        for i in 0..n {
            let Some(&e) = rary(k).v.get(i) else { break };
            h = mix(h.rotate_left(7) ^ key_hash(th, e, false)?);
        }
        Ok(h)
    })
}

/// Match the Integer exposed by #hash even on fast paths. A user-defined
/// #hash returning (e.g.) 1.hash must contribute the same bits as 1.
pub fn key_hash(th: &mut Thread, k: Value, cmp_id: bool) -> R<u64> {
    if cmp_id || k.is_fixnum() || k.is_static_sym() || !k.is_heap() && !k.is_flonum() {
        // hashed by address: it must never move
        jdruby_gc::pin_permanent(k);
        return Ok(mix(k.0) >> 2);
    }
    if is_float(k) {
        let f = float_val(k);
        return Ok(mix(if f == 0.0 { 0 } else { f.to_bits() }) >> 2);
    }
    match kind_of_heap(k) {
        x if x == Kind::String as u8 => Ok(hash_bytes(&rstr(k).s) >> 2),
        x if x == Kind::Bignum as u8 => Ok(mix(hash_bytes(&rbig(k).n.to_signed_bytes_le())) >> 2),
        x if x == Kind::Array as u8 && uses_identity_array(k) => Ok(array_hash(th, k)? >> 2),
        _ => {
            if uses_identity(k, sym::HASH) {
                jdruby_gc::pin_permanent(k);
                return Ok(mix(k.0) >> 2);
            }
            let mut r = call(th, k, sym::HASH, &[])?;
            if !r.is_fixnum() && !is_bignum(r) && r.is_heap() && !is_float(r) {
                // rb_hash: a non-Integer #hash result goes through to_int
                if let Some(i) = call_opt(th, r, intern("to_int"), &[])? {
                    r = i;
                }
            }
            if r.is_fixnum() {
                Ok(r.as_fixnum() as u64)
            } else if is_bignum(r) {
                Ok(hash_bytes(&rbig(r).n.to_signed_bytes_le()))
            } else {
                Err(th.raise(vm().c.type_error, "can't convert to Integer"))
            }
        }
    }
}
fn uses_identity_array(k: Value) -> bool {
    match find_method(class_of(k), sym::HASH) {
        Some(m) => rme(m).owner == vm().c.array && rme(m).kind == MeKind::Builtin,
        None => true,
    }
}

pub fn key_eql(th: &mut Thread, a: Value, b: Value) -> R<bool> {
    if a == b {
        return Ok(true);
    }
    if is_float(a) && is_float(b) {
        return Ok(float_val(a) == float_val(b));
    }
    if !a.is_heap() || !b.is_heap() {
        return Ok(false);
    }
    let (ka, kb) = (kind_of_heap(a), kind_of_heap(b));
    if ka == Kind::String as u8 && kb == Kind::String as u8 {
        return Ok(rstr(a).s == rstr(b).s);
    }
    if ka == Kind::Bignum as u8 && kb == Kind::Bignum as u8 {
        return Ok(rbig(a).n == rbig(b).n);
    }
    if ka == Kind::Array as u8 && kb == Kind::Array as u8 {
        if rary(a).v.len() != rary(b).v.len() {
            return Ok(false);
        }
        // recursive arrays: a pair already being compared is assumed equal
        if REC_EQL.with(|r| r.borrow().contains(&(a.0, b.0))) {
            return Ok(true);
        }
        REC_EQL.with(|r| r.borrow_mut().push((a.0, b.0)));
        let mut res = Ok(true);
        for i in 0..rary(a).v.len() {
            let (x, y) = (rary(a).v[i], rary(b).v.get(i).copied().unwrap_or(Value::UNDEF));
            match key_eql(th, x, y) {
                Ok(true) => {}
                r => {
                    res = r;
                    break;
                }
            }
        }
        REC_EQL.with(|r| r.borrow_mut().pop());
        return res;
    }
    if uses_identity(a, sym::EQL) {
        return Ok(false);
    }
    Ok(call(th, a, sym::EQL, &[b])?.truthy())
}

fn find(th: &mut Thread, h: Value, k: Value) -> R<(u64, Option<usize>)> {
    let cmp_id = rhash(h).h.cmp_id;
    // cpx4: small tables: identity scan before hashing, for keys whose hash
    // cannot change after insertion (immediates, frozen Strings, Symbols,
    // classes and modules).
    // A Fixnum or static Symbol is eql? only to itself, so its miss is final.
    // The hash code returned with a hit is unused by the callers.
    // `JDRUBY_HASH_SCAN=0` disables.
    let mut miss_final = false;
    if rhash(h).h.len() <= 16 && hash_scan_on() && (!k.is_heap() || is_symbol(k) || is_string(k) && is_frozen(k) || crate::class::is_class_or_module(k)) {
        for (i, e) in rhash(h).h.entries().iter().enumerate() {
            if e.key == k {
                return Ok((0, Some(i)));
            }
        }
        miss_final = k.is_fixnum() || k.is_static_sym();
    }
    let hc = key_hash(th, k, cmp_id)?;
    if miss_final {
        return Ok((hc, None));
    }
    let mut i = rhash(h).h.chain_head(hc);
    while i != NONE {
        let e = rhash(h).h.entries()[i as usize];
        if !e.key.is_undef() && e.hash == hc as u32 && (e.key == k || !cmp_id && key_eql(th, k, e.key)?) {
            return Ok((hc, Some(i as usize)));
        }
        // key_eql may run Ruby code that mutates the table: re-read it
        let d = &rhash(h).h;
        if i as usize >= d.len() {
            break;
        }
        i = d.chain_next(i, hc);
    }
    Ok((hc, None))
}

pub fn hash_len(h: Value) -> usize {
    rhash(h).h.live
}
#[inline]
fn hash_scan_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| !std::env::var("JDRUBY_HASH_SCAN").is_ok_and(|v| v == "0"))
}
pub fn hash_get(th: &mut Thread, h: Value, k: Value) -> R<Option<Value>> {
    if rhash(h).h.live == 0 {
        return Ok(None);
    }
    Ok(find(th, h, k)?.1.map(|i| rhash(h).h.entries()[i].val))
}
/// `hash[k]` with default value / default proc.
pub fn hash_aref(th: &mut Thread, h: Value, k: Value) -> R {
    if let Some(v) = hash_get(th, h, k)? {
        return Ok(v);
    }
    hash_default(th, h, k)
}
pub fn hash_default(th: &mut Thread, h: Value, k: Value) -> R {
    let d = &rhash(h).h;
    if d.default_proc.truthy() {
        let p = d.default_proc;
        return call_proc(th, p, &[h, k], Value::NIL);
    }
    if class_of(h) != vm().c.hash {
        if let Some(m) = find_method(class_of(h), intern("default")) {
            if rme(m).owner != vm().c.hash {
                return call(th, h, intern("default"), &[k]);
            }
        }
    }
    Ok(d.default)
}
/// al3: `hash_set` for an internal table never seen by Ruby code (Array#uniq,
/// #|, #& ...): String keys are stored as is (CRuby ary_add_hash /
/// rb_hash_add_new_element: no copy+freeze per String element).
pub fn hash_set_nodup(th: &mut Thread, h: Value, k: Value, v: Value) -> R<()> {
    if !is_string(k) || is_frozen(k) {
        return hash_set(th, h, k, v);
    }
    let (hc, at) = find(th, h, k)?;
    let d = &mut rhash(h).h;
    match at {
        Some(i) => {
            d.entries_mut()[i].val = v;
            d.entry_barrier(i, 1, v);
        }
        None => {
            d.push_raw(k, v, hc);
            d.live += 1;
            let i = d.len() - 1;
            d.entry_barrier(i, 0, k);
            d.entry_barrier(i, 1, v);
        }
    }
    Ok(())
}
pub fn hash_set(th: &mut Thread, h: Value, k: Value, v: Value) -> R<()> {
    if is_frozen(h) {
        return Err(raise_frozen(th, h));
    }
    let (hc, at) = find(th, h, k)?;
    let d = &mut rhash(h).h;
    match at {
        Some(i) => {
            d.entries_mut()[i].val = v;
            d.entry_barrier(i, 1, v);
        }
        None => {
            if d.iter_lev > 0 {
                return Err(th.raise(vm().c.runtime_error, "can't add a new key into hash during iteration"));
            }
            // only a plain String key is copied+frozen; String subclasses are stored as is
            // (CRuby 4.0; ActiveSupport Hash#to_param relies on the key's own #to_param)
            let k = if is_string(k) && !d.cmp_id && !is_frozen(k) && crate::class::real_class(hdr(k).class) == vm().c.string {
                let c = str_new_class(&rstr(k).s, str_enc(k), vm().c.string);
                freeze(c)
            } else {
                k
            };
            d.push_raw(k, v, hc);
            d.live += 1;
            let i = d.len() - 1;
            d.entry_barrier(i, 0, k);
            d.entry_barrier(i, 1, v);
        }
    }
    Ok(())
}
pub fn hash_delete(th: &mut Thread, h: Value, k: Value) -> R<Option<Value>> {
    if is_frozen(h) {
        return Err(raise_frozen(th, h));
    }
    if rhash(h).h.live == 0 {
        return Ok(None);
    }
    let (_, at) = find(th, h, k)?;
    let d = &mut rhash(h).h;
    Ok(at.map(|i| {
        let v = d.entries()[i].val;
        d.entries_mut()[i].key = Value::UNDEF;
        d.entries_mut()[i].val = Value::NIL;
        d.live -= 1;
        if d.iter_lev == 0 && d.len() > 16 && d.live * 2 < d.len() {
            d.rebuild();
        }
        v
    }))
}
pub fn hash_clear(h: Value) {
    let d = &mut rhash(h).h;
    // buffers become garbage (an emptied big table does not keep them);
    // inline storage stays
    if !d.ent_buf().is_null() {
        d.ent = std::ptr::null_mut();
        d.cap = 0;
    }
    d.n = 0;
    d.idx = std::ptr::null_mut();
    d.mask = 0;
    d.live = 0;
}
/// Snapshot of live pairs in insertion order. Inside a builtin the copied
/// Values are rooted until it returns (like `GcVec::clone`, buf.rs
/// `root_snapshot`): a block that deletes from / clears the Hash while the
/// builtin walks the snapshot must not free them.
pub fn hash_pairs(h: Value) -> Vec<(Value, Value)> {
    let v: Vec<(Value, Value)> = rhash(h).h.entries().iter().filter(|e| !e.key.is_undef()).map(|e| (e.key, e.val)).collect();
    if hash_check() {
        check_pairs(h, &v);
    }
    let th = crate::vm::main_thread();
    if th.rooting {
        th.temps.extend(v.iter().flat_map(|&(a, b)| [a, b]).filter(|x| x.is_heap()));
    }
    v
}
/// `JDRUBY_HASH_CHECK=1` (debug aid): `hash_pairs` aborts with the Ruby
/// backtrace when a key or value is not a live heap object whose class is
/// one (a dangling reference read from the table).
fn hash_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JDRUBY_HASH_CHECK").is_some())
}
#[cold]
fn check_pairs(h: Value, v: &[(Value, Value)]) {
    let ok = |x: Value| !x.is_heap() || (jdruby_gc::is_heap_object(x.0) && jdruby_gc::is_heap_object(hdr(x).class.0));
    for (i, &(k, val)) in v.iter().enumerate() {
        for (what, x) in [("key", k), ("val", val)] {
            if ok(x) {
                continue;
            }
            let d = &rhash(h).h;
            let hf = hdr(h).flags;
            let xf = if jdruby_gc::is_heap_object(x.0) { format!("{:#x} class={:#x}", hdr(x).flags, hdr(x).class.0) } else { "not an object start".into() };
            let bf = d.ent_buf();
            let bflags = if bf.is_null() { 0 } else { unsafe { (*bf).flags } };
            eprintln!(
                "jdruby HASH_CHECK: hash {:#x} flags={hf:#x} n={} live={} cap={} ent={:p} buf={:p} bufflags={bflags:#x} inline={}: entry {i} {what} {:#x} ({xf})",
                h.0, d.n, d.live, d.cap, d.ent, bf, d.ent == d.inline_ptr(), x.0
            );
            for l in crate::exc::backtrace(crate::vm::main_thread(), 0).iter().take(40) {
                eprintln!("  {l}");
            }
            std::process::abort();
        }
    }
}
/// Raw slot `i` (for iteration that tolerates mutation): `None` past the end,
/// `Some(None)` for a deleted slot.
pub fn hash_slot(h: Value, i: usize) -> Option<Option<(Value, Value)>> {
    rhash(h).h.entries().get(i).map(|e| if e.key.is_undef() { None } else { Some((e.key, e.val)) })
}
/// Iterates with the "no new keys during iteration" guard.
pub fn hash_each(th: &mut Thread, h: Value, mut f: impl FnMut(&mut Thread, Value, Value) -> R<()>) -> R<()> {
    rhash(h).h.iter_lev += 1;
    let mut i = 0;
    let mut r = Ok(());
    while let Some(slot) = hash_slot(h, i) {
        if let Some((k, v)) = slot {
            if let Err(e) = f(th, k, v) {
                r = Err(e);
                break;
            }
        }
        i += 1;
    }
    rhash(h).h.iter_lev -= 1;
    r
}
pub fn hash_rehash(th: &mut Thread, h: Value) -> R<()> {
    let pairs = hash_pairs(h);
    let _g = root_scope();
    root_pairs(&pairs);
    hash_clear(h);
    for (k, v) in pairs {
        hash_set(th, h, k, v)?;
    }
    Ok(())
}
pub fn hash_from_pairs(th: &mut Thread, pairs: &[(Value, Value)]) -> R {
    let h = hash_with_capacity(pairs.len());
    for &(k, v) in pairs {
        hash_set(th, h, k, v)?;
    }
    Ok(h)
}
/// Copies table contents (not default/proc) from `src` into empty `dst`.
pub fn hash_copy_into(dst: Value, src: Value) {
    if hash_check() {
        let _ = hash_pairs(src);
    }
    if dst == src {
        return;
    }
    let n = rhash(src).h.len();
    let (old_idx, old_mask) = (rhash(dst).h.idx, rhash(dst).h.mask);
    {
        // keep dst's storage when it fits (`replace` into a used Hash, dup
        // into a pre-sized one): no new buffer
        let d = &mut rhash(dst).h;
        let keep = !d.ent.is_null() && n <= d.cap as usize;
        let (ent, cap) = (d.ent, d.cap);
        hash_clear(dst);
        if keep {
            // no allocation follows: the index stays referenced (and is
            // rechained in place below when its size fits)
            let d = &mut rhash(dst).h;
            d.ent = ent;
            d.cap = cap;
            d.idx = old_idx;
            d.mask = old_mask;
        }
    }
    if n > rhash(dst).h.cap as usize {
        // may collect: src is re-read afterwards
        rhash(dst).h.regrow(n);
    }
    let s = &rhash(src).h;
    let d = &mut rhash(dst).h;
    unsafe { std::ptr::copy_nonoverlapping(s.ent, d.ent, n) };
    d.n = n as u32;
    d.live = s.live;
    d.cmp_id = s.cmp_id;
    let ix = !s.idx.is_null();
    let nb = s.mask as usize + 1;
    if !ix || n == 0 {
        // small (unindexed) or empty copy: drop a kept index
        d.idx = std::ptr::null_mut();
        d.mask = 0;
    }
    if n == 0 {
        return;
    }
    unsafe {
        let b = d.ent_buf();
        if !b.is_null() && (*b).flags & jdruby_gc::GC_LARGE != 0 {
            jdruby_gc::remember_slots(b, d.ent as *const Value, n * ENTRY_WORDS);
        } else {
            jdruby_gc::remember(dst.as_ptr());
        }
    }
    if ix {
        d.build_index(nb.max((n * 2).next_power_of_two()));
    }
}
/// Rewire a copied table for Ractor delivery without invoking Ruby
/// #hash or #eql? on a partially copied graph. Only keys hashed by
/// address need new hash bits and bucket links.
pub fn hash_relocate_entries(h: Value, copies: &std::collections::HashMap<Value, Value>) {
    let d = &mut rhash(h).h;
    let mut reindex = false;
    for i in 0..d.len() {
        let old = d.entries()[i];
        if old.key.is_undef() {
            continue;
        }
        if let Some(&key) = copies.get(&old.key).filter(|&&key| key != old.key) {
            let identity = d.cmp_id || (!is_string(key) && !is_array(key) && uses_identity(key, sym::HASH));
            if identity {
                jdruby_gc::pin_permanent(key);
                d.entries_mut()[i].hash = (mix(key.0) >> 2) as u32;
                reindex = true;
            }
            d.entries_mut()[i].key = key;
            d.entry_barrier(i, 0, key);
        }
        if let Some(&value) = copies.get(&old.val).filter(|&&v| v != old.val) {
            d.entries_mut()[i].val = value;
            d.entry_barrier(i, 1, value);
        }
    }
    if reindex && !d.idx.is_null() {
        d.build_index(d.mask as usize + 1);
    }
}
/// `Hash#default=` (barriered).
pub fn hash_set_default(h: Value, v: Value) {
    rhash(h).h.default = v;
    wb(h, v);
}
/// `Hash#default_proc=` (barriered).
pub fn hash_set_default_proc(h: Value, v: Value) {
    rhash(h).h.default_proc = v;
    wb(h, v);
}
