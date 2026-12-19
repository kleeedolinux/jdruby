//! T_DATA objects (TypedData and legacy Data_Wrap_Struct), GC integration
//! and the ruby_xmalloc family.
//!
//! GC contract for C:
//! * C locals holding VALUEs: safe (conservative stack scan pins them).
//! * `rb_gc_register_address(&v)` / `rb_global_variable`: the slot is read
//!   on every collection by a root provider ([`roots`]).
//! * `rb_gc_register_mark_object(v)`: v is kept alive forever.
//! * Data objects: `dmark` runs when the object is traced, with the
//!   visitor reachable from `rb_gc_mark*` through `VISITOR`.
//! * Generational safety: a Data type without RUBY_TYPED_WB_PROTECTED may
//!   store young VALUEs into its struct without barriers. Such objects are
//!   tracked in `UNPROTECTED`; during a young collection every already-old
//!   (marked) one has its `dmark` re-run from the root provider, which is
//!   exactly what a remembered-set entry would do.
use crate::jmp::raise;
use crate::*;
use jdruby_gc::Visitor;
use jdruby_runtime::*;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void};

#[repr(C)]
pub struct DataTypeFns {
    pub dmark: Option<unsafe extern "C" fn(*mut c_void)>,
    pub dfree: usize,
    pub dsize: Option<unsafe extern "C" fn(*const c_void) -> usize>,
    pub dcompact: Option<unsafe extern "C" fn(*mut c_void)>,
    pub reserved: [*mut c_void; 1],
}
#[repr(C)]
pub struct DataType {
    pub wrap_struct_name: *const c_char,
    pub function: DataTypeFns,
    pub parent: *const DataType,
    pub data: *mut c_void,
    pub flags: Value,
}
pub const RUBY_TYPED_FREE_IMMEDIATELY: u64 = 1;
pub const RUBY_TYPED_EMBEDDABLE: u64 = 2;
pub const RUBY_TYPED_WB_PROTECTED: u64 = 1 << 5;
pub const RUBY_TYPED_DECL_MARKING: u64 = 1 << 14;

/// Layout shared with C (`struct RTypedData` / `struct RData` in jd_api.h):
/// data, type, dmark, dfree.
#[repr(C)]
pub struct CData {
    pub data: *mut c_void,
    pub ty: *const DataType,
    pub mark: Option<unsafe extern "C" fn(*mut c_void)>,
    pub free: usize,
    pub obj: u64,
    /// class of the object (rb_obj_class): a dup'ed payload has obj 0, and dup of that copy
    /// looked up class_of(0): "can't dup Nokogiri::HTML5::Document" (actiontext). compat5
    pub klass: Value,
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_data_struct(v: Value) -> *mut CData {
    need_data(v)
}

static mut VISITOR: *mut Visitor = std::ptr::null_mut();
static mut UNPROTECTED: Option<HashSet<u64>> = None;
static mut ADDRS: Vec<*mut Value> = Vec::new();
static mut MARK_OBJS: Vec<Value> = Vec::new();
// A first assignment can allocate the Ractor's storage. Its pointer
// may already be the only owner of Ruby objects in the C extension.
static mut PENDING_RACTOR_MARK: Option<(DataCallback, *mut c_void)> = None;

fn unprotected() -> &'static mut HashSet<u64> {
    unsafe { UNPROTECTED.get_or_insert_with(HashSet::new) }
}

type DataCallback = unsafe extern "C" fn(*mut c_void);

unsafe fn mark_with(f: DataCallback, ptr: *mut c_void, v: &mut Visitor) {
    let prev = VISITOR;
    VISITOR = v;
    f(ptr);
    VISITOR = prev;
}
unsafe fn run_mark(d: &CData, v: &mut Visitor) {
    if let Some(f) = d.mark.filter(|_| !d.data.is_null()) {
        mark_with(f, d.data, v);
    }
}

impl Payload for CData {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.klass);
        unsafe { run_mark(self, v) }
    }
    /// `dup`/`clone`: CRuby allocates through the class's allocator and then
    /// calls `initialize_copy`; take the fresh allocation's payload.
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        let cls = if self.klass.is_heap() { self.klass } else { class_of(Value(self.obj)) };
        let f = unsafe { crate::method::rb_get_alloc_func(cls) };
        if f.is_null() {
            return None;
        }
        let o = crate::jmp::catch(|| unsafe {
            let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(f);
            g(cls)
        })
        .ok()?;
        let d = cdata_of(o)?;
        let n = CData { data: d.data, ty: d.ty, mark: d.mark, free: d.free, obj: 0, klass: cls };
        d.data = std::ptr::null_mut();
        Some(Box::new(n))
    }
}
impl Drop for CData {
    fn drop(&mut self) {
        unprotected().remove(&self.obj);
        if self.data.is_null() {
            return;
        }
        unsafe {
            match self.free {
                0 => {}
                usize::MAX => free(self.data),
                f => {
                    let g: unsafe extern "C" fn(*mut c_void) = std::mem::transmute(f);
                    g(self.data)
                }
            }
        }
    }
}

unsafe fn roots(v: &mut Visitor) {
    if let Some((mark, ptr)) = PENDING_RACTOR_MARK {
        mark_with(mark, ptr, v);
    }
    for &p in ADDRS.iter() {
        let x = *p;
        if x.is_heap() && jdruby_gc::is_heap_object(x.0) {
            v.visit_value(x);
        }
    }
    for &x in MARK_OBJS.iter() {
        v.visit_value(x);
    }
    // young collection: old unprotected Data objects act as remembered
    let objs: Vec<u64> = unprotected().iter().copied().collect();
    for o in objs {
        let h = o as *mut jdruby_abi::Header;
        if (*h).flags & jdruby_gc::GC_MARK != 0 {
            // no `typed()` here: it records a write barrier
            if let Some(p) = &(*(h as *mut RTyped)).p {
                let a: &dyn std::any::Any = &**p;
                if let Some(d) = a.downcast_ref::<CData>() {
                    run_mark(d, v);
                } else if let Some(locals) = a.downcast_ref::<RactorLocals>() {
                    locals.mark_pointers(v);
                }
            }
        }
    }
}

pub fn init_gc() {
    jdruby_gc::add_root_provider(roots);
}

// Ractor-local C storage. All threads of a Ractor share the same Ruby
// Thread.main. A hidden, traced payload on that thread also works before
// Ruby's Ractor class has been loaded. Keys contain no Ruby references.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RactorStorageType {
    mark: Option<DataCallback>,
    free: Option<DataCallback>,
}
#[no_mangle]
pub static rb_ractor_local_storage_type_free: RactorStorageType = RactorStorageType { mark: None, free: Some(ruby_xfree) };

pub struct RactorLocalKey {
    id: usize,
    ty: RactorStorageType,
}
#[derive(Clone, Copy)]
enum RactorLocal {
    Ruby(Value),
    Pointer(*mut c_void, RactorStorageType),
}
#[derive(Default)]
struct RactorLocals {
    obj: u64,
    slots: HashMap<usize, RactorLocal>,
}
impl RactorLocals {
    // A C extension may store a young Ruby object in an old pointer
    // without a write barrier. Revisit its mark callback on minor GCs.
    unsafe fn mark_pointers(&self, v: &mut Visitor) {
        for entry in self.slots.values() {
            if let RactorLocal::Pointer(ptr, RactorStorageType { mark: Some(mark), .. }) = entry {
                mark_with(*mark, *ptr, v);
            }
        }
    }
}
impl Payload for RactorLocals {
    fn trace(&mut self, v: &mut Visitor) {
        for entry in self.slots.values_mut() {
            if let RactorLocal::Ruby(value) = entry {
                v.visit_slot(value);
            }
        }
        unsafe { self.mark_pointers(v) }
    }
}
impl Drop for RactorLocals {
    fn drop(&mut self) {
        unprotected().remove(&self.obj);
        // Like CRuby, release only the last pointer assigned to each key.
        // A caller replacing an earlier pointer owns the old allocation.
        for entry in self.slots.values() {
            if let RactorLocal::Pointer(ptr, RactorStorageType { free: Some(free), .. }) = entry {
                unsafe { free(*ptr) }
            }
        }
    }
}
unsafe fn ractor_local_get(k: *mut RactorLocalKey) -> Option<RactorLocal> {
    let owner = crate::misc::rb_thread_main();
    let obj = ivar_get(owner, intern("__ractor_native_storage"));
    typed::<RactorLocals>(obj)?.slots.get(&(*k).id).copied()
}
unsafe fn ractor_local_set(k: *mut RactorLocalKey, entry: RactorLocal) {
    let _g = root_scope();
    let owner = root(crate::misc::rb_thread_main());
    let slot = intern("__ractor_native_storage");
    let mut obj = ivar_get(owner, slot);
    if obj.is_nil() {
        let previous = PENDING_RACTOR_MARK;
        if let RactorLocal::Pointer(ptr, ty) = entry {
            PENDING_RACTOR_MARK = ty.mark.map(|mark| (mark, ptr));
        }
        obj = root(typed_new(vm().c.object, Kind::Data, Box::<RactorLocals>::default()));
        typed::<RactorLocals>(obj).unwrap().obj = obj.0;
        ivar_set_raw(owner, slot, obj);
        PENDING_RACTOR_MARK = previous;
    }
    let locals = typed::<RactorLocals>(obj).unwrap();
    match entry {
        RactorLocal::Ruby(value) => wb(obj, value),
        RactorLocal::Pointer(_, ty) if ty.mark.is_some() => {
            unprotected().insert(obj.0);
        }
        _ => {}
    }
    locals.slots.insert((*k).id, entry);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr_newkey(ty: *const RactorStorageType) -> *mut RactorLocalKey {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT_KEY: AtomicUsize = AtomicUsize::new(1);
    let key = ruby_xmalloc(std::mem::size_of::<RactorLocalKey>()).cast::<RactorLocalKey>();
    key.write(RactorLocalKey { id: NEXT_KEY.fetch_add(1, Ordering::Relaxed), ty: ty.as_ref().copied().unwrap_or_default() });
    key
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr(k: *mut RactorLocalKey) -> *mut c_void {
    match ractor_local_get(k) {
        Some(RactorLocal::Pointer(ptr, _)) => ptr,
        _ => std::ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_ptr_set(k: *mut RactorLocalKey, ptr: *mut c_void) {
    ractor_local_set(k, RactorLocal::Pointer(ptr, (*k).ty));
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_newkey() -> *mut RactorLocalKey {
    rb_ractor_local_storage_ptr_newkey(std::ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value(k: *mut RactorLocalKey) -> Value {
    let mut value = Value::NIL;
    rb_ractor_local_storage_value_lookup(k, &mut value);
    value
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_lookup(k: *mut RactorLocalKey, out: *mut Value) -> bool {
    if let Some(RactorLocal::Ruby(value)) = ractor_local_get(k) {
        if !out.is_null() {
            *out = value;
        }
        true
    } else {
        false
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ractor_local_storage_value_set(k: *mut RactorLocalKey, value: Value) {
    let _g = root_scope();
    ractor_local_set(k, RactorLocal::Ruby(root(value)));
}

extern "C" {
    fn malloc(n: usize) -> *mut c_void;
    fn calloc(n: usize, m: usize) -> *mut c_void;
    fn realloc(p: *mut c_void, n: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

pub fn cdata_of(v: Value) -> Option<&'static mut CData> {
    if !v.is_heap() || !is_kind(v, Kind::Data) {
        return None;
    }
    typed::<CData>(v)
}
fn need_data(v: Value) -> &'static mut CData {
    match cdata_of(v) {
        Some(d) => d,
        None => {
            let c = if v.is_heap() { class_name(class_of(v)) } else { recv_desc(v) };
            raise(vm().c.type_error, &format!("wrong argument type {c} (expected data)"))
        }
    }
}

fn wrap(klass: Value, datap: *mut c_void, ty: *const DataType, mark: Option<unsafe extern "C" fn(*mut c_void)>, free: usize) -> Value {
    let klass = if klass.is_heap() { klass } else { vm().c.object };
    let d = CData { data: datap, ty, mark, free, obj: 0, klass };
    let v = typed_new(klass, Kind::Data, Box::new(d));
    let protected = !ty.is_null() && unsafe { (*ty).flags.0 & RUBY_TYPED_WB_PROTECTED != 0 };
    if let Some(d) = typed::<CData>(v) {
        d.obj = v.0;
    }
    if mark.is_some() && !protected {
        unprotected().insert(v.0);
    }
    v
}

#[no_mangle]
pub unsafe extern "C" fn rb_data_object_wrap(klass: Value, datap: *mut c_void, dmark: Option<unsafe extern "C" fn(*mut c_void)>, dfree: usize) -> Value {
    wrap(klass, datap, std::ptr::null(), dmark, dfree)
}
#[no_mangle]
pub unsafe extern "C" fn rb_data_object_zalloc(klass: Value, size: usize, dmark: Option<unsafe extern "C" fn(*mut c_void)>, dfree: usize) -> Value {
    let p = ruby_xcalloc(1, size);
    wrap(klass, p, std::ptr::null(), dmark, dfree)
}
#[no_mangle]
pub unsafe extern "C" fn rb_data_typed_object_wrap(klass: Value, datap: *mut c_void, ty: *const DataType) -> Value {
    wrap(klass, datap, ty, (*ty).function.dmark, (*ty).function.dfree)
}
#[no_mangle]
pub unsafe extern "C" fn rb_data_typed_object_zalloc(klass: Value, size: usize, ty: *const DataType) -> Value {
    let p = ruby_xcalloc(1, size);
    rb_data_typed_object_wrap(klass, p, ty)
}
#[no_mangle]
pub unsafe extern "C" fn rb_data_object_make(klass: Value, dmark: Option<unsafe extern "C" fn(*mut c_void)>, dfree: usize, datap: *mut *mut c_void, size: usize) -> Value {
    let v = rb_data_object_zalloc(klass, size, dmark, dfree);
    *datap = need_data(v).data;
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_data_typed_object_make(klass: Value, ty: *const DataType, datap: *mut *mut c_void, size: usize) -> Value {
    let v = rb_data_typed_object_zalloc(klass, size, ty);
    *datap = need_data(v).data;
    v
}
/// `DATA_PTR(obj)` / `RTYPEDDATA_DATA(obj)` as an lvalue.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_data_ptr_ref(v: Value) -> *mut *mut c_void {
    &mut need_data(v).data
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_data_type(v: Value) -> *const DataType {
    need_data(v).ty
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_typeddata_p(v: Value) -> c_int {
    cdata_of(v).map(|d| !d.ty.is_null()).unwrap_or(false) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_typeddata_inherited_p(child: *const DataType, parent: *const DataType) -> c_int {
    let mut c = child;
    while !c.is_null() {
        if c == parent {
            return 1;
        }
        c = (*c).parent;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_typeddata_is_kind_of(v: Value, ty: *const DataType) -> c_int {
    match cdata_of(v) {
        Some(d) if !d.ty.is_null() => rb_typeddata_inherited_p(d.ty, ty),
        _ => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_typeddata_is_instance_of(v: Value, ty: *const DataType) -> c_int {
    match cdata_of(v) {
        Some(d) => (d.ty == ty) as c_int,
        _ => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_typeddata(v: Value, ty: *const DataType) -> *mut c_void {
    if rb_typeddata_is_kind_of(v, ty) == 0 {
        let got = if v.is_heap() && is_kind(v, Kind::Data) {
            match cdata_of(v) {
                Some(d) if !d.ty.is_null() => cstr((*d.ty).wrap_struct_name).to_string(),
                _ => class_name(class_of(v)),
            }
        } else {
            crate::object::type_desc(v)
        };
        raise(vm().c.type_error, &format!("wrong argument type {} (expected {})", got, cstr((*ty).wrap_struct_name)));
    }
    need_data(v).data
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_data_get(v: Value) -> *mut c_void {
    need_data(v).data
}

// ---- GC API ----------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_gc_register_address(p: *mut Value) {
    ADDRS.push(p);
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_unregister_address(p: *mut Value) {
    ADDRS.retain(|&x| x != p);
}
#[no_mangle]
pub unsafe extern "C" fn rb_global_variable(p: *mut Value) {
    ADDRS.push(p);
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_register_mark_object(v: Value) {
    jdruby_gc::pin_permanent(v);
    if v.is_heap() {
        MARK_OBJS.push(v);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_mark(v: Value) {
    if !VISITOR.is_null() && v.is_heap() {
        (*VISITOR).visit_value(v); // C may hold copies: pins (CRuby: rb_gc_mark pins)
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_mark_movable(v: Value) {
    rb_gc_mark(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_mark_maybe(v: Value) {
    if !VISITOR.is_null() {
        (*VISITOR).visit_conservative(v.0);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_mark_locations(start: *const Value, end: *const Value) {
    let mut p = start;
    while p < end {
        rb_gc_mark_maybe(*p);
        p = p.add(1);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_mark_tbl(_t: *mut c_void) {}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_location(v: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc() {
    jdruby_gc::collect(true);
    if crate::misc::ruby_thread_has_gvl_p() != 0 {
        if let Some(drain) = vm().hooks.drain_io { drain(); }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_start() -> Value {
    rb_gc();
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_enable() -> Value {
    Value::from_bool(jdruby_gc::set_disabled(false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_disable() -> Value {
    Value::from_bool(jdruby_gc::set_disabled(true))
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_count() -> usize {
    let s = jdruby_gc::stats();
    (s.young_collections + s.full_collections) as usize
}
#[no_mangle]
pub unsafe extern "C" fn rb_during_gc() -> c_int {
    (!VISITOR.is_null()) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_adjust_memory_usage(diff: isize) {
    jdruby_gc::adjust_external(diff);
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_writebarrier(a: Value, b: Value) {
    if a.is_heap() {
        wb(a, b);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_writebarrier_unprotect(a: Value) {
    if a.is_heap() {
        remember_obj(a);
        if cdata_of(a).is_some() {
            unprotected().insert(a.0);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_writebarrier_remember(a: Value) {
    if a.is_heap() {
        remember_obj(a);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_guarded_ptr(p: *const Value) -> *const Value {
    p
}
#[no_mangle]
pub unsafe extern "C" fn rb_gc_guarded_ptr_val(p: *const Value, _v: Value) -> *const Value {
    p
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_hide(v: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_reveal(v: Value, _k: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_memerror() -> ! {
    raise(vm().c.no_memory_error, "failed to allocate memory")
}

// ---- xmalloc ------------------------------------------------------------------------
fn oom(p: *mut c_void, n: usize) -> *mut c_void {
    if p.is_null() && n != 0 {
        unsafe { rb_memerror() }
    }
    p
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xmalloc(n: usize) -> *mut c_void {
    oom(malloc(n.max(1)), n)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xmalloc2(n: usize, size: usize) -> *mut c_void {
    let t = n.checked_mul(size).unwrap_or_else(|| raise(vm().c.argument_error, "malloc: possible integer overflow"));
    ruby_xmalloc(t)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xcalloc(n: usize, size: usize) -> *mut c_void {
    oom(calloc(n.max(1), size.max(1)), n * size)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xrealloc(p: *mut c_void, n: usize) -> *mut c_void {
    oom(realloc(p, n.max(1)), n)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xrealloc2(p: *mut c_void, n: usize, size: usize) -> *mut c_void {
    let t = n.checked_mul(size).unwrap_or_else(|| raise(vm().c.argument_error, "realloc: possible integer overflow"));
    ruby_xrealloc(p, t)
}
#[no_mangle]
pub unsafe extern "C" fn ruby_xfree(p: *mut c_void) {
    if !p.is_null() {
        free(p)
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_alloc_tmp_buffer(store: *mut Value, len: isize) -> *mut c_void {
    let p = ruby_xmalloc(len.max(1) as usize);
    // the buffer is owned by a Data object so it is freed with it
    *store = wrap(vm().c.object, p, std::ptr::null(), None, usize::MAX);
    p
}
#[no_mangle]
pub unsafe extern "C" fn rb_alloc_tmp_buffer_with_count(store: *mut Value, len: usize, _cnt: usize) -> *mut c_void {
    rb_alloc_tmp_buffer(store, len as isize)
}
#[no_mangle]
pub unsafe extern "C" fn rb_free_tmp_buffer(store: *mut Value) {
    if let Some(d) = cdata_of(*store) {
        free(d.data);
        d.data = std::ptr::null_mut();
    }
    *store = Value::FALSE;
}
