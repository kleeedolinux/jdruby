//! Classes and modules: creation, singleton classes, include/prepend/extend,
//! ancestors (MRO), method tables, method lookup caches, constants, instance,
//! class variables, and the ergonomic builtin registration API (`def`...).
use crate::fx::{FxHashMap, FxHashSet};
use crate::*;
use jdruby_gc::Visitor;

pub type AllocFn = fn(&mut Thread, Value) -> R;

#[repr(C)]
pub struct RClass {
    pub h: Header,
    /// Class-level ivar spill buffer (same place as `RObject::ivars`).
    pub ivars: Value,
    pub d: *mut ClassData,
}
const _: () = assert!(std::mem::offset_of!(RClass, ivars) == crate::obj::OBJ_IVARS_OFFSET);

/// A copied module has its own constant entries, but both copies refer
/// to the same pending autoload. Settling it leaves the sibling's constant
/// name visible to #constants without triggering another require.
#[derive(Clone, Default)]
pub struct AutoloadTable {
    entries: FxHashMap<u64, std::sync::Arc<AutoloadRequest>>,
}
struct AutoloadRequest {
    path: String,
    active: std::sync::atomic::AtomicBool,
}
impl AutoloadTable {
    pub fn get(&self, id: &u64) -> Option<&String> {
        let r = self.entries.get(id)?;
        r.active.load(std::sync::atomic::Ordering::Relaxed).then_some(&r.path)
    }
    pub fn contains_key(&self, id: &u64) -> bool {
        self.get(id).is_some()
    }
    pub fn insert(&mut self, id: u64, path: String) {
        let request = AutoloadRequest { path, active: std::sync::atomic::AtomicBool::new(true) };
        self.entries.insert(id, std::sync::Arc::new(request));
    }
    pub fn remove(&mut self, id: &u64) -> Option<()> {
        let r = self.entries.remove(id)?;
        r.active.store(false, std::sync::atomic::Ordering::Relaxed);
        Some(())
    }
    pub fn keys(&self) -> impl Iterator<Item = &u64> {
        self.entries.keys()
    }
}

/// Owned by the declaring module. Neither these strings nor deprecation
/// flags should outlive that module and follow a reused heap address.
#[derive(Clone, Default)]
pub struct ConstMetadata {
    pub(crate) sites: FxHashMap<u64, String>,
    pub(crate) deprecated: FxHashSet<u64>,
}

#[derive(Default)]
pub struct ClassData {
    pub name: Option<String>,
    pub superclass: Value,
    pub is_module: bool,
    pub singleton: bool,
    pub attached: Value,
    pub mtable: FxHashMap<u64, Value>,
    pub consts: FxHashMap<u64, Value>,
    pub const_order: Vec<u64>,
    pub private_consts: FxHashSet<u64>,
    pub const_metadata: Option<Box<ConstMetadata>>,
    pub autoload: AutoloadTable,
    pub includes: Vec<Value>,
    pub prepends: Vec<Value>,
    pub anc: Vec<Value>,
    pub anc_serial: u64,
    pub mcache: FxHashMap<u64, Value>,
    pub mcache_serial: u64,
    pub iv_index: FxHashMap<u64, u32>,
    pub iv_names: Vec<u64>,
    pub cvars: FxHashMap<u64, Value>,
    pub lexical_parent: Value,
    pub alloc: Option<AllocFn>,
    pub subclasses: Vec<Value>,
    /// `initialize` resolved for `Class#new` at `init_serial` (method serial).
    pub init_me: Value,
    pub init_serial: u64,
    /// Modules that extended / were included into: used by `included_modules`.
    pub serial: u64,
    /// Plain-object instances allocated while the class had no known ivars
    /// (obj.rs `class_obj_cap`: only the first one gets the generous guess).
    pub ivless_allocs: u32,
}

impl ClassData {
    pub fn forget_constant(&mut self, name: Value) {
        self.private_consts.remove(&name.0);
        if let Some(md) = &mut self.const_metadata {
            md.sites.remove(&name.0);
            md.deprecated.remove(&name.0);
            if md.sites.is_empty() && md.deprecated.is_empty() {
                self.const_metadata = None;
            }
        }
    }

    #[inline]
    pub fn deprecated_const(&self, name: Value) -> bool {
        self.const_metadata.as_ref().is_some_and(|md| md.deprecated.contains(&name.0))
    }

    pub(crate) fn trace(&mut self, v: &mut Visitor) {
        v.visit_value(self.superclass);
        v.visit_value(self.attached);
        v.visit_value(self.lexical_parent);
        for x in self.mtable.values().chain(self.consts.values()).chain(self.cvars.values()) {
            v.visit_value(*x);
        }
        // `subclasses` is weak (as in CRuby): pruned by `subclasses_weak` after each
        // collection, so anonymous subclasses can be collected (compat4).
        for x in self.includes.iter().chain(self.prepends.iter()).chain(self.anc.iter()) {
            v.visit_value(*x);
        }
        for x in self.mcache.values() {
            v.visit_value(*x);
        }
        v.visit_value(self.init_me);
    }
}

/// Every heap-allocated `ClassData` (stable Box addresses) whose `subclasses` list is
/// pruned after each collection; entries are removed when the class is finalized.
static CLASS_DATAS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
/// gcx5: young-entry state of the subclass lists / the global method cache
/// (`jdruby_gc::WeakTable`).
static SUBCLASSES_WT: jdruby_gc::WeakTable = jdruby_gc::WeakTable::new();
static CLASS_WEAK_ONCE: std::sync::Once = std::sync::Once::new();
fn lock_class_datas() -> std::sync::MutexGuard<'static, Vec<usize>> {
    CLASS_DATAS.lock().unwrap_or_else(|e| e.into_inner())
}
unsafe fn subclasses_weak(cx: &jdruby_gc::WeakCtx) {
    if cx.skip(&SUBCLASSES_WT) {
        return;
    }
    let all: Vec<usize> = lock_class_datas().clone();
    for p in all {
        let d = &mut *(p as *mut ClassData);
        d.subclasses.retain(|&s| cx.is_alive(s));
        for s in d.subclasses.iter_mut() {
            *s = cx.forwarded(*s);
        }
    }
    cx.done(&SUBCLASSES_WT);
}
pub(crate) fn register_class_data(d: *mut ClassData) {
    CLASS_WEAK_ONCE.call_once(|| jdruby_gc::add_weak_callback(subclasses_weak));
    lock_class_datas().push(d as usize);
}
/// rt25 (`JDRUBY_MEM_STATS`): Rust-heap bytes of every live `ClassData`
/// (box + table capacities, hashbrown layout estimate), per field group.
pub fn class_mem_stats() -> String {
    fn hm<K, V, S>(m: &std::collections::HashMap<K, V, S>) -> usize {
        let c = m.capacity();
        if c == 0 {
            return 0;
        }
        let buckets = (c * 8 / 7).next_power_of_two().max(4);
        buckets * (std::mem::size_of::<(K, V)>() + 1) + 16
    }
    fn hs<K, S>(m: &std::collections::HashSet<K, S>) -> usize {
        let c = m.capacity();
        if c == 0 {
            return 0;
        }
        (c * 8 / 7).next_power_of_two().max(4) * (std::mem::size_of::<K>() + 1) + 16
    }
    fn vc<T>(v: &Vec<T>) -> usize {
        v.capacity() * std::mem::size_of::<T>()
    }
    let all: Vec<usize> = lock_class_datas().clone();
    let (mut n, mut sing, mut bx, mut mt, mut mc, mut co, mut anc, mut iv, mut other, mut mc_n) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    for p in all {
        let d = unsafe { &*(p as *const ClassData) };
        n += 1;
        sing += d.singleton as usize;
        bx += std::mem::size_of::<ClassData>();
        mt += hm(&d.mtable);
        mc += hm(&d.mcache);
        mc_n += d.mcache.len();
        co += hm(&d.consts) + vc(&d.const_order) + hs(&d.private_consts) + hm(&d.autoload.entries);
        if let Some(md) = &d.const_metadata {
            co += std::mem::size_of::<ConstMetadata>() + hm(&md.sites) + hs(&md.deprecated);
            co += md.sites.values().map(String::capacity).sum::<usize>();
        }
        anc += vc(&d.anc) + vc(&d.includes) + vc(&d.prepends) + vc(&d.subclasses);
        iv += hm(&d.iv_index) + vc(&d.iv_names) + hm(&d.cvars);
        other += d.name.as_ref().map_or(0, |s| s.capacity());
    }
    let mb = |x: usize| x as f64 / 1048576.0;
    format!(
        "JDMEM classes n={n} singleton={sing} box={:.1} mtable={:.1} mcache={:.1} (entries {mc_n}) consts={:.1} anc+incl+subcl={:.1} ivtables={:.1} names={:.1} total={:.1} (ClassData {} B)",
        mb(bx),
        mb(mt),
        mb(mc),
        mb(co),
        mb(anc),
        mb(iv),
        mb(other),
        mb(bx + mt + mc + co + anc + iv + other),
        std::mem::size_of::<ClassData>()
    )
}
pub(crate) fn unregister_class_data(d: *mut ClassData) {
    let mut g = lock_class_datas();
    if let Some(i) = g.iter().rposition(|&p| p == d as usize) {
        g.swap_remove(i);
    }
}

/// Class data of a class/module. Value fields stored through it need `wb(c, v)`
/// (use `class_push` for the Vec fields).
#[inline(always)]
pub fn cdata(c: Value) -> &'static mut ClassData {
    unsafe { &mut *(*(c.as_ptr() as *mut RClass)).d }
}
#[inline(always)]
pub fn cdata_raw(c: Value) -> &'static mut ClassData {
    cdata(c)
}
/// Barriered push onto a `ClassData` Vec field of `c`.
#[inline]
pub fn class_push(c: Value, f: impl FnOnce(&mut ClassData) -> &mut Vec<Value>, v: Value) {
    // (subclass lists are weak: `subclasses_weak`)
    SUBCLASSES_WT.touch_if_young(v);
    f(cdata(c)).push(v);
    wb(c, v);
}
pub fn is_class(v: Value) -> bool {
    is_kind(v, Kind::Class)
}
pub fn is_module(v: Value) -> bool {
    is_kind(v, Kind::Module)
}
pub fn is_class_or_module(v: Value) -> bool {
    is_class(v) || is_module(v)
}

/// Creates a class/module object without naming it.
pub fn class_alloc(superclass: Value, module: bool) -> Value {
    let vm = vm();
    let meta = if module { vm.c.module } else { vm.c.class };
    let kind = if module { Kind::Module } else { Kind::Class };
    let v = alloc_raw(std::mem::size_of::<RClass>(), kind, meta);
    let d = Box::new(ClassData {
        superclass,
        is_module: module,
        attached: Value::NIL,
        lexical_parent: Value::NIL,
        alloc: if superclass.is_heap() { cdata(superclass).alloc } else { None },
        ..Default::default()
    });
    unsafe { (*(v.as_ptr() as *mut RClass)).d = Box::into_raw(d) };
    register_class_data(unsafe { (*(v.as_ptr() as *mut RClass)).d });
    if superclass.is_heap() {
        class_push(superclass, |d| &mut d.subclasses, v);
        // A subclass of a class with a singleton class gets its own metaclass
        // so class methods are inherited.
        if hdr(superclass).flags & FL_SINGLETON != 0 {
            singleton_class_of(v);
        }
    }
    vm.hier_serial += 1;
    v
}
pub fn class_new(superclass: Value) -> Value {
    class_alloc(superclass, false)
}
pub fn module_new() -> Value {
    class_alloc(Value::NIL, true)
}

/// `outer::name = class`; names anonymous classes.
pub fn define_class_under(outer: Value, name: &str, superclass: Value) -> Value {
    let s = intern(name);
    if let Some(c) = const_get_own(outer, s) {
        return c;
    }
    let c = class_new(superclass);
    const_set(outer, s, c);
    c
}
pub fn define_class(name: &str, superclass: Value) -> Value {
    define_class_under(vm().c.object, name, superclass)
}
pub fn define_module_under(outer: Value, name: &str) -> Value {
    let s = intern(name);
    if let Some(c) = const_get_own(outer, s) {
        return c;
    }
    let m = module_new();
    const_set(outer, s, m);
    m
}
pub fn define_module(name: &str) -> Value {
    define_module_under(vm().c.object, name)
}

#[inline]
pub fn class_of(v: Value) -> Value {
    let c = &vm().c;
    if v.is_heap() {
        return hdr(v).class;
    }
    if v.is_fixnum() {
        c.integer
    } else if v.is_flonum() {
        c.float
    } else if v.is_static_sym() {
        c.symbol
    } else if v.is_nil() {
        c.nil
    } else if v == Value::TRUE {
        c.true_
    } else {
        c.false_
    }
}
/// First non-singleton class at or above `c`.
pub fn real_class(mut c: Value) -> Value {
    while c.is_heap() && cdata(c).singleton {
        c = cdata(c).superclass;
    }
    c
}
pub fn obj_class(v: Value) -> Value {
    real_class(class_of(v))
}
pub fn superclass_of(c: Value) -> Value {
    let mut s = cdata(c).superclass;
    while s.is_heap() && cdata(s).singleton {
        s = cdata(s).superclass;
    }
    s
}

/// Singleton class, created on demand. `None` for immediates that cannot
/// have one (Integer, Float, Symbol). nil/true/false return their class.
/// `JDRUBY_SINGLETON_BUMP=1`: every new singleton class bumps the global
/// method and hierarchy serials (the old behaviour; kill switch).
fn singleton_bump() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_SINGLETON_BUMP").is_ok_and(|v| v == "1"))
}

pub fn singleton_class_of(obj: Value) -> Option<Value> {
    let vm = vm();
    if !obj.is_heap() {
        return if obj.is_nil() {
            Some(vm.c.nil)
        } else if obj == Value::TRUE {
            Some(vm.c.true_)
        } else if obj == Value::FALSE {
            Some(vm.c.false_)
        } else {
            None
        };
    }
    let h = hdr(obj);
    if h.flags & FL_SINGLETON != 0 {
        return Some(h.class);
    }
    let k = h.kind_bits();
    let sup = if k == Kind::Class as u8 {
        let s = cdata(obj).superclass;
        if s.is_heap() { singleton_class_of(s).unwrap() } else { vm.c.class }
    } else {
        h.class
    };
    // the singleton class of a plain object is itself an instance of the metaclass of the
    // object's class (CRuby make_singleton_class: METACLASS_OF(real class)), so the class's
    // singleton methods answer on it: `obj.singleton_class.hooks` (rspec-core example.rb:463)
    let meta_class = if k == Kind::Class as u8 || k == Kind::Module as u8 || !h.class.is_heap() {
        vm.c.class
    } else {
        singleton_class_of(real_class(h.class)).unwrap_or(vm.c.class)
    };
    let sc = alloc_raw(std::mem::size_of::<RClass>(), Kind::Class, meta_class);
    let d = Box::new(ClassData {
        superclass: sup,
        singleton: true,
        attached: obj,
        lexical_parent: Value::NIL,
        alloc: None,
        ..Default::default()
    });
    unsafe { (*(sc.as_ptr() as *mut RClass)).d = Box::into_raw(d) };
    let h = hdr(obj);
    h.class = sc;
    jdruby_gc::fl_set(obj, FL_SINGLETON);
    wb(obj, sc);
    // A new singleton class of a plain object changes no other class's
    // ancestors or method table: caches keyed by the object's old class
    // simply miss on the new one. Rails creates several per request, and a
    // global bump flushed every ancestors list, per-class method cache and
    // call cache (yj3: ~15k find_method + ~900 MRO rebuilds per request).
    // Classes and modules keep the bump (their metaclass chain).
    if k == Kind::Class as u8 || k == Kind::Module as u8 || singleton_bump() {
        vm.hier_serial += 1;
        vm.method_serial += 1;
    }
    Some(sc)
}

pub fn singleton_class(th: &mut Thread, obj: Value) -> R {
    if is_bignum(obj) || is_float(obj) {
        return Err(th.type_error("can't define singleton"));
    }
    match singleton_class_of(obj) {
        Some(c) => Ok(c),
        None => Err(th.raise(vm().c.type_error, "can't define singleton")),
    }
}
/// Once Ruby can send messages to a class's metaclass, give it its own
/// metaclass so it inherits methods defined on its superclass's metaclass.
/// Creating just one level here avoids an infinite tower during bootstrap.
pub fn exposed_singleton_class(th: &mut Thread, obj: Value) -> R {
    let sc = singleton_class(th, obj)?;
    if is_class(obj) {
        singleton_class_of(sc);
    }
    Ok(sc)
}

// ---- names -------------------------------------------------------------------
pub fn class_name_opt(c: Value) -> Option<String> {
    if !c.is_heap() {
        return None;
    }
    cdata(c).name.clone()
}
/// `Foo`, `Foo::Bar`, `#<Class:Foo>` (singleton), `#<Class:0x...>` (anonymous).
pub fn class_name(c: Value) -> String {
    if !c.is_heap() {
        return String::from("?");
    }
    let d = cdata(c);
    if let Some(n) = &d.name {
        return n.clone();
    }
    if d.singleton {
        let a = d.attached;
        if is_class_or_module(a) {
            return format!("#<Class:{}>", class_name(a));
        }
        return format!("#<Class:{}>", any_to_s(a));
    }
    format!("#<{}:{}>", if d.is_module { "Module" } else { "Class" }, addr_str(c))
}
pub fn addr_str(v: Value) -> String {
    format!("0x{:016x}", v.0)
}
/// `#<Foo:0x...>` / `#<Foo>` default `to_s`.
pub fn any_to_s(v: Value) -> String {
    format!("#<{}:{}>", class_name(obj_class(v)), addr_str(v))
}

// ---- ancestors ---------------------------------------------------------------
fn mro_collect(m: Value, out: &mut Vec<Value>, skip: &[Value]) {
    let d = cdata(m);
    for &p in d.prepends.iter().rev() {
        mro_collect(p, out, skip);
    }
    if !skip.contains(&m) {
        out.push(m);
    }
    for &i in d.includes.iter().rev() {
        mro_collect(i, out, skip);
    }
}
/// Within one side of the class origin a shared dependency keeps its last
/// position. Prepending a module already included on the other side or by a
/// superclass creates another occurrence before the class.
fn mro_segment(modules: &[Value], out: &mut Vec<Value>, skip: &[Value]) {
    if modules.is_empty() {
        return;
    }
    let mut all = Vec::new();
    for &m in modules.iter().rev() {
        mro_collect(m, &mut all, skip);
    }
    let start = out.len();
    for &x in all.iter().rev() {
        if !out[start..].contains(&x) {
            out.push(x);
        }
    }
    out[start..].reverse();
}
/// Method resolution order of `c` (cached; recomputed after any hierarchy change).
pub fn ancestors(c: Value) -> &'static [Value] {
    let serial = vm().hier_serial;
    let d = cdata(c);
    if d.anc_serial == serial && !d.anc.is_empty() {
        return &d.anc;
    }
    let sup = if !d.is_module && d.superclass.is_heap() { ancestors(d.superclass) } else { &[] };
    let mut out = Vec::with_capacity(1 + sup.len() + d.includes.len() + d.prepends.len());
    mro_segment(&d.prepends, &mut out, &[]);
    out.push(c);
    mro_segment(&d.includes, &mut out, sup);
    out.extend_from_slice(sup);
    let d = cdata(c);
    d.anc = out;
    d.anc_serial = serial;
    remember_obj(c);
    &d.anc
}
pub fn class_includes(c: Value, m: Value) -> bool {
    let anc = ancestors(c);
    if anc.len() <= 12 || !isa_cache_on() {
        return anc.contains(&m);
    }
    // cpx4: direct-mapped per-thread cache of long ancestor scans (Rails model /
    // controller classes have 60-100 ancestors; `Module#===`, `is_a?`, rescue
    // matching). Key (class, module, hier_serial, GC generation): any hierarchy
    // change bumps hier_serial; every collection bumps ISA_GEN, so a freed or
    // moved class never answers for another. `JDRUBY_ISA_CACHE=0` disables.
    let serial = vm().hier_serial;
    let gen = gc_gen();
    let i =((c.0 >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ m.0.wrapping_mul(0xC2B2_AE3D_27D4_EB4F)) >> 54;
    ISA_CACHE.with(|t| {
        let t = unsafe { &mut *t.get() };
        let e = &mut t[i as usize & (ISA_N - 1)];
        if e[0] == c.0 && e[1] == m.0 && e[2] == serial && e[3] >> 1 == gen {
            return e[3] & 1 != 0;
        }
        let r = anc.contains(&m);
        *e = [c.0, m.0, serial, gen << 1 | r as u64];
        r
    })
}
const ISA_N: usize = 1024;
thread_local! {
    static ISA_CACHE: std::cell::UnsafeCell<[[u64; 4]; ISA_N]> = const { std::cell::UnsafeCell::new([[0; 4]; ISA_N]) };
}
static ISA_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static ISA_GEN_ONCE: std::sync::Once = std::sync::Once::new();
/// cpx4: generation number bumped by every collection (per-thread caches keyed
/// by class addresses compare it: a freed class's address may be reused).
#[inline]
pub(crate) fn gc_gen() -> u64 {
    ISA_GEN_ONCE.call_once(|| jdruby_gc::add_weak_callback(isa_weak));
    ISA_GEN.load(std::sync::atomic::Ordering::Relaxed)
}
unsafe fn isa_weak(_cx: &jdruby_gc::WeakCtx) {
    ISA_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
#[inline]
fn isa_cache_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| {
        let on = !std::env::var("JDRUBY_ISA_CACHE").is_ok_and(|v| v == "0");
        if on {
            gc_gen();
        }
        on
    })
}
pub fn is_a(obj: Value, c: Value) -> bool {
    let k = class_of(obj);
    k == c || class_includes(k, c)
}
fn core_operator(name: Value) -> bool {
    matches!(sym_str(name), "+" | "-" | "*" | "/" | "%" | "<" | "<=" | ">" | ">=" | "==" | "!=" | "[]" | "[]=" | "<<" | "!")
}
/// `m` (and its ancestors) was inserted into an ancestor chain (include,
/// extend, prepend): method resolution can change only for the names those
/// modules define, so only the compiled units depending on those names are
/// invalidated (rt18; `extend JDRuby::Annotations` used to invalidate every
/// unit). Core-operator assumptions are keyed by redefinition bit, not by
/// name, and an inserted module may shadow an inherited builtin operator
/// (`!` of BasicObject): a module defining any operator invalidates all.
fn hier_changed_for(m: Value) {
    let vm = vm();
    vm.hier_serial += 1;
    vm.method_serial += 1;
    vm.const_serial += 1;
    let mut names: Vec<u64> = Vec::new();
    for &a in ancestors(m) {
        names.extend(cdata(a).mtable.keys().copied());
    }
    if names.iter().any(|&n| core_operator(Value(n))) {
        crate::assume::all_changed();
        return;
    }
    for n in names {
        crate::assume::resolution_changed(Value(n));
    }
}
pub fn include_module(th: &mut Thread, c: Value, m: Value) -> R<()> {
    if !is_module(m) {
        return Err(th.raise(vm().c.type_error, format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
    }
    if c == m || ancestors(m).contains(&c) {
        return Err(th.raise(vm().c.argument_error, "cyclic include detected"));
    }
    if ancestors(c).contains(&m) {
        return Ok(());
    }
    class_push(c, |d| &mut d.includes, m);
    hier_changed_for(m);
    Ok(())
}
pub fn prepend_module(th: &mut Thread, c: Value, m: Value) -> R<()> {
    if !is_module(m) {
        return Err(th.raise(vm().c.type_error, format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
    }
    if cdata(c).prepends.contains(&m) {
        return Ok(());
    }
    class_push(c, |d| &mut d.prepends, m);
    hier_changed_for(m);
    if vm().booted {
        crate::assume::prepended(c, m);
    }
    Ok(())
}
pub fn extend_object(th: &mut Thread, obj: Value, m: Value) -> R<()> {
    let sc = singleton_class(th, obj)?;
    include_module(th, sc, m)
}

// ---- method entries ------------------------------------------------------------
pub fn me_new(owner: Value, name: Value, kind: MeKind, visi: Visi) -> Value {
    let v = alloc_raw(std::mem::size_of::<RMe>(), Kind::Internal, Value::FALSE);
    set_kbits(v, INT_ME);
    let m = rme(v);
    m.owner = owner;
    m.name = name;
    m.orig_name = name;
    m.kind = kind;
    m.visi = visi;
    m.blk_ok = false;
    m.arity = -1;
    m.func = crate::call::builtin_tramp;
    m.cref = Value::NIL;
    m.extra = Value::NIL;
    m.ic = [0, 0];
    v
}
pub fn me_dup(me: Value) -> Value {
    let o = rme(me);
    let v = me_new(o.owner, o.name, o.kind, o.visi);
    let m = rme(v);
    m.orig_name = o.orig_name;
    m.arity = o.arity;
    m.func = o.func;
    m.rfn = o.rfn;
    m.meta_raw = o.meta_raw; // cg32: a stub reference is copied as is
    m.cref = o.cref;
    m.extra = o.extra;
    m.blk_ok = o.blk_ok;
    if o.kind == MeKind::Bmethod {
        m.ic[0] = o.ic[0];
    }
    v
}
/// Installs a method entry in `c`'s own table.
pub fn add_method(c: Value, name: Value, me: Value) {
    let vm = vm();
    if dstats_on() {
        dstats_add_method(c, name);
    }
    cdata(c).mtable.insert(name.0, me);
    wb(c, me);
    vm.method_serial += 1;
    crate::assume::method_added(name, me);
    // a method of a refinement counts as a redefinition of the refined class's
    // operator (inline fast paths do not know about refinements); restoring
    // the builtin entry (alias back) clears the bit again (assume::op_state)
    let rt = refinement_target(c);
    let c = rt.unwrap_or(c);
    if vm.booted && is_module(c) && core_operator(name) {
        crate::assume::module_operator_changed(c, name);
    }
    let bit = crate::assume::op_bit(c, name);
    if bit != 0 {
        let m = rme(me);
        let f = if rt.is_none() && matches!(m.kind, MeKind::Builtin) { m.rfn.map(|f| f as usize) } else { None };
        let on = crate::assume::op_state(bit, name, f, vm.booted);
        if vm.booted {
            if on {
                vm.redef |= bit;
                crate::assume::op_redefined(bit);
            } else {
                vm.redef &= !bit;
            }
        }
    }
}

// Per-class method caches (`mcache`) hold method entries, not code, so a
// `method_serial` bump that only swaps code (a tier-2 install: call caches
// must refill to see the new code pointer) need not flush them (yj3: ~500
// installs per Rails server run each flushed every class's cache).
// MT_ALIAS = newest method_serial known to have the method tables of epoch
// MT_EPOCH; any other bump starts a new epoch at the next lookup.
static MT_ALIAS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MT_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Epoch of the method tables (key of the per-class method caches).
#[inline]
fn mtable_epoch() -> u64 {
    use std::sync::atomic::Ordering::Relaxed;
    let s = vm().method_serial;
    if s != MT_ALIAS.load(Relaxed) {
        MT_EPOCH.fetch_add(1, Relaxed);
        MT_ALIAS.store(s, Relaxed);
    }
    MT_EPOCH.load(Relaxed)
}

/// Bumps `method_serial` for a change of method CODE only (no method table
/// or hierarchy change): call caches refill, per-class method caches stay.
/// `JDRUBY_CODE_BUMP_FLUSH=1`: flush those too (old behaviour).
pub fn code_bump() {
    use std::sync::atomic::Ordering::Relaxed;
    static FLUSH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let v = vm();
    let clean = v.method_serial == MT_ALIAS.load(Relaxed) && !*FLUSH.get_or_init(|| std::env::var("JDRUBY_CODE_BUMP_FLUSH").is_ok_and(|v| v == "1"));
    v.method_serial += 1;
    if clean {
        MT_ALIAS.store(v.method_serial, Relaxed);
    }
}

// cg27: `JDRUBY_DISPATCH_STATS=1` counters, printed at exit by the driver:
// [0] per-class method cache misses (ancestor walks), [1] find_method
// calls, [2] call-site cache misses in `call::dispatch`, [3] epochs.
pub static DSTATS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
static DSTATS_ADD: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);
#[inline]
pub fn dstats_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_DISPATCH_STATS").is_ok_and(|v| v != "0"))
}
#[cold]
fn dstats_add_method(c: Value, name: Value) {
    let k = format!("{}#{}", class_name_opt(c).unwrap_or_else(|| "?".into()), crate::sym::sym_str(name));
    *DSTATS_ADD.lock().unwrap().get_or_insert_with(Default::default).entry(k).or_insert(0) += 1;
}
static DSTATS_MISS: std::sync::Mutex<Option<std::collections::HashMap<(u8, u64), u64>>> = std::sync::Mutex::new(None);
/// A `call::dispatch` lookup that the site cache did not answer: no cache
/// (runtime funcall), an empty cache, or a filled one that missed.
#[cold]
pub fn dstats_site_miss(cls: Value, name: Value, null: bool, filled: bool, caller: &dyn Fn() -> String) {
    DSTATS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let k = if null { 0 } else if filled { 2 } else { 1 };
    *DSTATS_MISS.lock().unwrap().get_or_insert_with(Default::default).entry((k, name.0)).or_insert(0) += 1;
    if null {
        // receiver class + caller (innermost frame: builtin or Ruby method)
        let mut g = DSTATS_NC.lock().unwrap();
        let m = g.get_or_insert_with(Default::default);
        let key = (cls.0, name.0, caller());
        if let Some(e) = m.get_mut(&key) {
            e.1 += 1;
        } else {
            let cn = class_name_opt(real_class_of_class(cls)).unwrap_or_else(|| "?".into());
            m.insert(key.clone(), (cn, 1));
        }
    }
}
fn real_class_of_class(c: Value) -> Value {
    let mut c = c;
    while cdata(c).singleton && cdata(c).superclass.is_heap() {
        c = cdata(c).superclass;
    }
    c
}
type NcMap = std::collections::HashMap<(u64, u64, String), (String, u64)>;
static DSTATS_NC: std::sync::Mutex<Option<NcMap>> = std::sync::Mutex::new(None);
/// The counters as one report (`JDRUBY_DISPATCH_STATS`).
pub fn dispatch_stats_report() -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let mut s = format!(
        "jdruby dispatch: mcache misses {} find_method {} site misses {} epochs {} method_serial {}\n",
        DSTATS[0].load(Relaxed),
        DSTATS[1].load(Relaxed),
        DSTATS[2].load(Relaxed),
        MT_EPOCH.load(Relaxed),
        vm().method_serial
    );
    if let Some(m) = DSTATS_MISS.lock().unwrap().as_ref() {
        for (k, what) in [(0u8, "no cache"), (1, "empty cache"), (2, "filled cache missed")] {
            let mut v: Vec<_> = m.iter().filter(|e| e.0 .0 == k).map(|e| (e.0 .1, *e.1)).collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            s.push_str(&format!("jdruby dispatch: site miss, {what}: {} total; top:\n", v.iter().map(|x| x.1).sum::<u64>()));
            for (n, c) in v.iter().take(15) {
                s.push_str(&format!("  {c:9} {}\n", crate::sym::sym_str(Value(*n))));
            }
        }
    }
    if let Some(m) = DSTATS_NC.lock().unwrap().as_ref() {
        let mut v: Vec<_> = m.iter().map(|(k, e)| (format!("{}#{} from {}", e.0, crate::sym::sym_str(Value(k.1)), k.2), e.1)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        s.push_str("jdruby dispatch: no-cache lookups by receiver class and caller; top:\n");
        for (k, c) in v.iter().take(50) {
            s.push_str(&format!("  {c:9} {k}\n"));
        }
    }
    if let Some(m) = DSTATS_ADD.lock().unwrap().as_ref() {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        s.push_str(&format!("jdruby dispatch: add_method {} distinct, {} total; top:\n", v.len(), v.iter().map(|x| *x.1).sum::<u64>()));
        for (k, n) in v.iter().take(30) {
            s.push_str(&format!("  {n:8} {k}\n"));
        }
    }
    s
}

/// Looks up `name` along the ancestors of `c`. Returns the method entry or
/// `None` (also for undefined methods).
pub fn find_method(c: Value, name: Value) -> Option<Value> {
    let serial = mtable_epoch();
    if dstats_on() {
        DSTATS[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let gi = gmc_index(c, name);
    if gmc_on() {
        let e = unsafe { &(*GMC.0.get())[gi] };
        if e[0] == c.0 && e[1] == name.0 && e[2] == serial {
            crate::cpx::bump(crate::cpx::C::gmc_hit);
            return Some(Value(e[3]));
        }
    }
    crate::cpx::bump(crate::cpx::C::gmc_miss);
    let r = find_method_pc(c, name, serial);
    if let Some(m) = r {
        if gmc_on() {
            gmc_fill(gi, c, name, serial, m);
        }
    }
    r
}

// cg27: global method cache in front of the per-class caches: a
// direct-mapped table of [class, name, method-table epoch, method entry].
// Runtime funcalls, operator slow paths and polymorphic sites (75% of the
// lookups that miss a call-site cache on the Rails server) look up here
// first. Weak: a GC callback drops entries whose class or entry died and
// forwards moved ones. `JDRUBY_GMC=0` disables it.
const GMC_N: usize = 4096;
struct Gmc(std::cell::UnsafeCell<[[u64; 4]; GMC_N]>);
unsafe impl Sync for Gmc {}
static GMC: Gmc = Gmc(std::cell::UnsafeCell::new([[0; 4]; GMC_N]));
static GMC_ONCE: std::sync::Once = std::sync::Once::new();
#[inline]
fn gmc_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| !std::env::var("JDRUBY_GMC").is_ok_and(|v| v == "0"))
}
#[inline]
fn gmc_index(c: Value, name: Value) -> usize {
    let h = (c.0 >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (name.0.wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    (h >> 52) as usize & (GMC_N - 1)
}
/// gcx5: slots of `GMC` filled with an entry that refers to a young object
/// (class, name or method) since the last collection, plus those that still
/// did at its end. A young collection can only free or (never) move young
/// objects, so `gmc_weak` examines just these slots then instead of all
/// 4096 x 3 headers (65 us per young collection on Rails, the largest weak
/// callback). `overflow`: too many to list, walk everything once.
struct GmcYoung(std::cell::UnsafeCell<(Vec<u32>, bool)>);
// (as `Gmc`: Ruby code runs on one OS thread at a time, the GC with it stopped)
unsafe impl Sync for GmcYoung {}
static GMC_YOUNG: GmcYoung = GmcYoung(std::cell::UnsafeCell::new((Vec::new(), true)));
#[inline]
fn gmc_fill(i: usize, c: Value, name: Value, serial: u64, m: Value) {
    GMC_ONCE.call_once(|| jdruby_gc::add_weak_callback(gmc_weak));
    if jdruby_gc::value_is_young(c) || jdruby_gc::value_is_young(m) || jdruby_gc::value_is_young(name) {
        let y = unsafe { &mut *GMC_YOUNG.0.get() };
        if y.0.len() < GMC_N {
            y.0.push(i as u32);
        } else {
            y.1 = true;
        }
    }
    unsafe { (*GMC.0.get())[i] = [c.0, name.0, serial, m.0] };
}
/// One slot of `gmc_weak`; true if the entry stays and still refers to a
/// young object.
#[inline]
unsafe fn gmc_weak_slot(cx: &jdruby_gc::WeakCtx, e: &mut [u64; 4]) -> bool {
    if e[0] == 0 {
        return false;
    }
    let (c, n, m) = (Value(e[0]), Value(e[1]), Value(e[3]));
    if !cx.is_alive(c) || !cx.is_alive(n) || !cx.is_alive(m) {
        *e = [0; 4];
        return false;
    }
    let (c, n, m) = (cx.forwarded(c), cx.forwarded(n), cx.forwarded(m));
    e[0] = c.0;
    e[1] = n.0;
    e[3] = m.0;
    cx.stays_young(c) || cx.stays_young(n) || cx.stays_young(m)
}
unsafe fn gmc_weak(cx: &jdruby_gc::WeakCtx) {
    let y = &mut *GMC_YOUNG.0.get();
    let g = &mut *GMC.0.get();
    if cx.young_gc() && !y.1 {
        let mut l = std::mem::take(&mut y.0);
        l.sort_unstable();
        l.dedup();
        l.retain(|&i| gmc_weak_slot(cx, &mut g[i as usize]));
        y.0 = l;
        return;
    }
    y.0.clear();
    y.1 = false;
    for (i, e) in g.iter_mut().enumerate() {
        if gmc_weak_slot(cx, e) {
            y.0.push(i as u32);
        }
    }
}

/// `find_method` below the global cache: the per-class cache, then the
/// ancestor walk.
fn find_method_pc(c: Value, name: Value, serial: u64) -> Option<Value> {
    let d = cdata(c);
    if d.mcache_serial != serial {
        d.mcache.clear();
        d.mcache_serial = serial;
    } else if let Some(&m) = d.mcache.get(&name.0) {
        crate::cpx::bump(crate::cpx::C::pc_hit);
        return if m == Value::FALSE { None } else { Some(m) };
    }
    if dstats_on() {
        DSTATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let mut found = Value::FALSE;
    for &a in ancestors(c) {
        if let Some(&m) = cdata(a).mtable.get(&name.0) {
            if rme(m).kind != MeKind::Undef {
                found = m;
            }
            break;
        }
    }
    cdata(c).mcache.insert(name.0, found);
    wb(c, found);
    if found == Value::FALSE { None } else { Some(found) }
}
/// Next method after the module `after` in the ancestors of `c` (super).
pub fn find_method_after(c: Value, after: Value, name: Value) -> Option<Value> {
    let anc = ancestors(c);
    let start = anc.iter().position(|&a| a == after)? + 1;
    find_method_from(anc, start, name)
}
/// A prepended module can also appear later via include. In that case the
/// invocation needs to remember which occurrence it entered so its own super
/// continues past that occurrence. The common case uses the original entry.
pub(crate) fn method_at(anc: &[Value], pos: usize, me: Value) -> Option<Value> {
    let m = rme(me);
    if m.kind == MeKind::Undef {
        return None;
    }
    if m.owner != anc[pos] || !is_module(m.owner) || matches!(m.kind, MeKind::AttrReader | MeKind::AttrWriter) || !anc[..pos].contains(&m.owner) {
        return Some(me);
    }
    let occurrence = anc[..pos].iter().filter(|&&a| a == m.owner).count();
    let copy = me_dup(me);
    rme(copy).ic[1] = occurrence as u64;
    Some(copy)
}
pub(crate) fn super_start(anc: &[Value], me: Value) -> Option<usize> {
    let m = rme(me);
    let skip = if matches!(m.kind, MeKind::AttrReader | MeKind::AttrWriter) { 0 } else { m.ic[1] as usize };
    match anc.iter().enumerate().filter(|&(_, &a)| a == m.owner).nth(skip) {
        Some((pos, _)) => Some(pos + 1),
        // Binding a module's UnboundMethod to an unrelated object inserts
        // that module before the receiver class for this call only.
        None if skip == 0 && is_module(m.owner) => Some(0),
        None => None,
    }
}
fn find_method_from(anc: &[Value], start: usize, name: Value) -> Option<Value> {
    for i in start..anc.len() {
        if let Some(&m) = cdata(anc[i]).mtable.get(&name.0) {
            return method_at(anc, i, m);
        }
    }
    None
}
pub fn find_super_method(c: Value, me: Value) -> Option<Value> {
    let anc = ancestors(c);
    find_method_from(anc, super_start(anc, me)?, rme(me).orig_name)
}
/// A visibility override stores no implementation. Resolve it against the
/// current ancestors of the receiver, stopping at an explicit undef.
pub fn method_body(c: Value, mut entry: Value) -> Option<Value> {
    while rme(entry).kind == MeKind::ZSuper {
        entry = find_super_method(c, entry)?;
    }
    Some(entry)
}
/// Native extensions can register rb_f_notimplement. Like a normal method,
/// it has an entry (also copied by alias) but respond_to? must report false.
pub fn method_implemented(me: Value) -> bool {
    rme(me).kind != MeKind::Builtin || rme(me).extra != Value::UNDEF
}
pub fn respond_to(v: Value, name: Value, include_private: bool) -> bool {
    match find_method(class_of(v), name) {
        Some(m) => method_implemented(m) && (include_private || rme(m).visi == Visi::Public),
        None => false,
    }
}

// ---- builtin registration API --------------------------------------------------
/// Defines a native method. `arity`: n >= 0 exact count, -1 any, -(n+1) at
/// least n (Ruby `Method#arity` convention). Builtins with optional
/// parameters use -1 and check with [`check_args`].
pub fn def_visi(c: Value, name: &str, arity: i32, f: RFn, visi: Visi) -> Value {
    let s = intern(name);
    let me = me_new(c, s, MeKind::Builtin, visi);
    rme(me).rfn = Some(f);
    rme(me).arity = arity;
    add_method(c, s, me);
    me
}
pub fn def(c: Value, name: &str, arity: i32, f: RFn) {
    def_visi(c, name, arity, f, Visi::Public);
}
pub fn def_private(c: Value, name: &str, arity: i32, f: RFn) {
    def_visi(c, name, arity, f, Visi::Private);
}
pub fn def_protected(c: Value, name: &str, arity: i32, f: RFn) {
    def_visi(c, name, arity, f, Visi::Protected);
}
/// Singleton (class) method.
pub fn def_s(c: Value, name: &str, arity: i32, f: RFn) {
    let sc = singleton_class_of(c).expect("singleton");
    def_visi(sc, name, arity, f, Visi::Public);
}
/// `module_function`: private instance method + public singleton method.
pub fn def_mf(m: Value, name: &str, arity: i32, f: RFn) {
    def_private(m, name, arity, f);
    def_s(m, name, arity, f);
}
/// Same method under several names.
pub fn def_alias(c: Value, new: &str, old: &str) {
    let o = intern(old);
    if let Some(&me) = cdata(c).mtable.get(&o.0) {
        let m = me_dup(me);
        rme(m).name = intern(new);
        add_method(c, intern(new), m);
    }
}
pub fn undef_method(c: Value, name: Value) {
    let me = me_new(c, name, MeKind::Undef, Visi::Public);
    add_method(c, name, me);
}
pub fn alias_method(th: &mut Thread, c: Value, new: Value, old: Value) -> R<()> {
    let lookup = |owner| {
        let entry = find_method(owner, old)?;
        Some((method_body(owner, entry)?, rme(entry).visi))
    };
    let fallback = || refinement_target(c).or_else(|| cdata(c).is_module.then_some(vm().c.object)).and_then(lookup);
    let Some((body, visi)) = lookup(c).or_else(fallback) else {
        return Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(old), if cdata(c).is_module { "module" } else { "class" }, class_name(c)), old, c));
    };
    let m = me_dup(body);
    rme(m).name = new;
    rme(m).visi = visi;
    if new != old && gvar_raw("$VERBOSE").truthy() && cdata(c).mtable.get(&new.0).is_some_and(|&prev| {
        rme(prev).orig_name == new && !matches!(rme(prev).kind, MeKind::ZSuper | MeKind::Undef)
    }) {
        let site = crate::exc::backtrace_site(th).map(|s| format!("{}: ", s)).unwrap_or_default();
        let msg = str_from(format!("{}warning: method redefined; discarding old {}\n", site, sym_str(new)));
        call(th, vm().c.warning, intern("warn"), &[msg])?;
    }
    // rb_alias: these names are always private (like def initialize)
    if matches!(sym_str(new), "initialize" | "initialize_copy" | "initialize_clone" | "initialize_dup" | "respond_to_missing?") {
        rme(m).visi = Visi::Private;
    }
    add_method(c, new, m);
    // alias / alias_method fire method_added (singleton_method_added) like def
    method_added_hook(th, c, new)
}
pub fn set_visibility(th: &mut Thread, c: Value, name: Value, visi: Visi) -> R<()> {
    // the class's own entry wins over a prepended module's (which would be
    // copied into the class and make its `super` loop)
    let own = cdata(c).mtable.get(&name.0).copied().filter(|&m| !matches!(rme(m).kind, MeKind::Undef));
    let me = match own.or_else(|| find_method(c, name)) {
        Some(m) => m,
        None => {
            let kind = if cdata(c).is_module { "module" } else { "class" };
            return Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(name), kind, class_name(c)), name, c));
        }
    };
    if rme(me).visi == visi {
        return Ok(());
    }
    if cdata(c).mtable.get(&name.0) == Some(&me) {
        rme(me).visi = visi;
        vm().method_serial += 1;
        crate::assume::method_changed(name);
    } else {
        // Keep the body on the ancestor. Redefining it must affect future
        // sends, while an alias or an already captured Method keeps its body.
        let m = me_new(c, name, MeKind::ZSuper, visi);
        add_method(c, name, m);
        // compat12: the new entry in `c` fires method_added (rb_add_method ZSUPER)
        crate::entry::method_added_hook(th, c, name)?;
    }
    Ok(())
}

// ---- constants -------------------------------------------------------------------
pub fn const_get_own(c: Value, name: Value) -> Option<Value> {
    cdata(c).consts.get(&name.0).copied()
}
// Assignment replaces the registration in the loading thread. Other threads
// still observe the declaration until the require call finishes.
#[derive(Clone)]
pub struct AutoloadDeclaration {
    pub path: String,
    pub site: Option<(String, u32)>,
}
struct ActiveAutoload {
    key: (u64, u64),
    thread: u64,
    declaration: AutoloadDeclaration,
}
static AUTOLOADING: std::sync::Mutex<Vec<ActiveAutoload>> = std::sync::Mutex::new(Vec::new());
pub fn autoload_in_progress(owner: Value, name: Value) -> bool {
    AUTOLOADING.lock().unwrap().iter().any(|e| e.key == (owner.0, name.0))
}
/// The autoload of `owner::name` is running in another thread.
pub fn autoload_in_progress_elsewhere(owner: Value, name: Value) -> bool {
    let me = crate::sched::sched_current().0;
    AUTOLOADING.lock().unwrap().iter().any(|e| e.key == (owner.0, name.0) && e.thread != me)
}
pub fn autoload_declaration_elsewhere(owner: Value, name: Value) -> Option<AutoloadDeclaration> {
    if !autoloads_active() {
        return None;
    }
    let me = crate::sched::sched_current().0;
    AUTOLOADING.lock().unwrap().iter().find(|e| e.key == (owner.0, name.0) && e.thread != me).map(|e| e.declaration.clone())
}
/// An autoload for `name` is registered in `owner` and would still run: not in progress,
/// its feature neither provided nor being required (CRuby autoload_defined_p).
pub fn autoload_pending(owner: Value, name: Value) -> bool {
    match cdata(owner).autoload.get(&name.0) {
        // being loaded by ANOTHER thread: defined (it will be once that require ends;
        // CRuby defined?(A::B) is "constant" there; compat5_autoload_race_paths.rb)
        Some(_) if autoload_in_progress_elsewhere(owner, name) => true,
        Some(path) => !autoload_in_progress(owner, name) && !resolve_feature(path).is_some_and(|f| feature_provided(&f)),
        None => false,
    }
}
/// Number of autoloads running (fast check for the constant-lookup paths).
pub static AUTOLOADS_ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn autoloads_active() -> bool {
    AUTOLOADS_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) != 0
}
pub fn autoload_begin(owner: Value, name: Value, path: &str) {
    let declaration = AutoloadDeclaration { path: path.to_owned(), site: crate::entry::const_site(owner, name) };
    let entry = ActiveAutoload { key: (owner.0, name.0), thread: crate::sched::sched_current().0, declaration };
    AUTOLOADING.lock().unwrap().push(entry);
    AUTOLOADS_ACTIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub fn autoload_end(owner: Value, name: Value) {
    let mut v = AUTOLOADING.lock().unwrap();
    if let Some(i) = v.iter().rposition(|e| e.key == (owner.0, name.0)) {
        v.remove(i);
        AUTOLOADS_ACTIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
    drop(v);
    // constant caches filled while the file was loading are dropped
    vm().const_serial += 1;
}
/// CRuby: while thread T runs the autoload of owner::name, the constant is visible only
/// to T; other threads wait until the require finished, then read it again.
pub fn autoload_wait_visible(th: &mut Thread, owner: Value, name: Value) -> R<()> {
    if autoloads_active() && autoload_in_progress_elsewhere(owner, name) {
        crate::sched::sched_wait(th, &mut || !autoload_in_progress_elsewhere(owner, name), None)?;
    }
    Ok(())
}
/// `Module#const_added(name)` after a Ruby-level constant definition (X = v, class X,
/// module X, const_set, autoload). Called before `inherited` for `class X < S` (CRuby).
pub fn const_added_hook(th: &mut Thread, c: Value, name: Value) -> R<()> {
    if is_class_or_module(c) && find_method(class_of(c), intern("const_added")).is_some() {
        call(th, c, intern("const_added"), &[name])?;
    }
    Ok(())
}
pub fn const_set(c: Value, name: Value, val: Value) {
    let d = cdata(c);
    // defining the constant settles a pending autoload for it (CRuby: the value
    // replaces the autoload entry)
    d.autoload.remove(&name.0);
    if d.consts.insert(name.0, val).is_none() {
        d.const_order.push(name.0);
    }
    wb(c, val);
    vm().const_serial += 1;
    if is_class_or_module(val) && !cdata(val).singleton && (cdata(val).name.is_none() || !name_permanent(val) && name_permanent(c)) && (c == vm().c.object || !lexically_inside(c, val)) {
        let n = sym_str(name);
        let full = if c == vm().c.object { n.to_string() } else { format!("{}::{}", class_name(c), n) };
        set_module_name(val, full, c);
    }
}
/// `c` is `m` or lexically nested in it.
fn lexically_inside(mut c: Value, m: Value) -> bool {
    for _ in 0..64 {
        if c == m {
            return true;
        }
        if !is_class_or_module(c) {
            return false;
        }
        c = cdata(c).lexical_parent;
    }
    false
}
/// The module's name is permanent (assigned through a constant of a
/// permanently named module), not anonymous or `set_temporary_name`d.
pub fn name_permanent(c: Value) -> bool {
    if c == vm().c.object {
        return true;
    }
    let d = cdata(c);
    match &d.name {
        Some(n) => !n.starts_with("#<") && ivar_get(c, intern("__tmpname")).is_nil(),
        None => false,
    }
}
/// Names `val` `full` (lexical parent `parent`) and renames the modules nested in
/// it whose names were derived from its previous (anonymous/temporary) name.
pub fn set_module_name(val: Value, full: String, parent: Value) {
    set_module_name_d(val, full, parent, 0)
}
fn set_module_name_d(val: Value, full: String, parent: Value, depth: u32) {
    let old = Some(class_name(val));
    if depth > 32 || old.as_deref() == Some(full.as_str()) {
        return;
    }
    let perm = is_class_or_module(parent) && name_permanent(parent);
    cdata(val).name = Some(full.clone());
    if is_class_or_module(parent) {
        cdata(val).lexical_parent = parent;
    }
    // A temporary name has no naming parent. Mark it before descending so
    // the names derived from it can follow later changes as well.
    ivar_set_raw(val, intern("__tmpname"), if perm { Value::NIL } else { Value::TRUE });
    let kids: Vec<(u64, Value)> = cdata(val).const_order.iter().filter_map(|k| cdata(val).consts.get(k).map(|v| (*k, *v))).collect();
    for (k, v) in kids {
        if v == val || !is_class_or_module(v) || cdata(v).singleton || cdata(v).lexical_parent != val || name_permanent(v) {
            continue;
        }
        let derived = match (&cdata(v).name, &old) {
            (Some(n), Some(o)) => n.strip_prefix(o.as_str()).and_then(|s| s.strip_prefix("::")) == Some(sym_str(Value(k))),
            (None, _) => true,
            _ => false,
        };
        if derived || perm {
            set_module_name_d(v, format!("{}::{}", full, sym_str(Value(k))), val, depth + 1);
        }
    }
}
/// Constant along the ancestors of `c` (then Object for modules).
/// Ancestors in constant-search order: the class's own constant table comes before its
/// prepended modules (CRuby keeps the const table on the class, the methods on the origin).
pub fn const_chain(c: Value) -> Vec<Value> {
    let mut a = ancestors(c).to_vec();
    if a.first() != Some(&c) {
        if let Some(i) = a.iter().position(|&x| x == c) {
            let k = a.remove(i);
            a.insert(0, k);
        }
    }
    a
}
pub fn const_lookup(c: Value, name: Value) -> Option<Value> {
    for a in const_chain(c) {
        if let Some(v) = const_get_own(a, name) {
            return Some(v);
        }
    }
    if cdata(c).is_module || cdata(c).singleton {
        for &a in ancestors(vm().c.object) {
            if let Some(v) = const_get_own(a, name) {
                return Some(v);
            }
        }
    }
    None
}
pub fn const_defined_anywhere(c: Value, name: Value) -> bool {
    // a pending autoload counts as defined, except while it is being loaded
    let pending = |a: Value| autoload_pending(a, name);
    if const_lookup(c, name).is_some() || ancestors(c).iter().any(|&a| pending(a)) {
        return true;
    }
    // modules (and singletons) also see Object's constants, autoloads included
    // (as const_lookup does): `module M; defined?(ALT::SSL); end`
    (cdata(c).is_module || cdata(c).singleton) && ancestors(vm().c.object).iter().any(|&a| pending(a))
}

/// `defined?(Mod::X)`: Mod's ancestors only; Object (and what it includes) is searched
/// only when Mod is Object itself (CRuby rb_const_defined_from / exclude Object).
pub fn const_defined_scoped(c: Value, name: Value) -> bool {
    let object = vm().c.object;
    for &a in ancestors(c).iter() {
        if a == object && c != object {
            // found in Object itself = not found; modules included in Object still count
            if const_get_own(a, name).is_some() || cdata(a).autoload.contains_key(&name.0) {
                return false;
            }
            continue;
        }
        if const_get_own(a, name).is_some() || autoload_pending(a, name) {
            // private constants are not defined? in the A::B form
            return !cdata(a).private_consts.contains(&name.0);
        }
    }
    false
}
/// The ancestor where a scoped lookup `c::name` finds `name`, if the constant is private
/// there (CRuby rb_const_search_from with visibility).
pub fn const_private_owner(c: Value, name: Value) -> Option<Value> {
    let object = vm().c.object;
    // Constants on the receiver take precedence over prepended modules.
    if const_get_own(c, name).is_some() || cdata(c).autoload.contains_key(&name.0) {
        return cdata(c).private_consts.contains(&name.0).then_some(c);
    }
    for &a in ancestors(c).iter() {
        if a == c {
            continue;
        }
        if a == object && c != object && const_get_own(a, name).is_none() {
            continue;
        }
        if const_get_own(a, name).is_some() || cdata(a).autoload.contains_key(&name.0) {
            return cdata(a).private_consts.contains(&name.0).then_some(a);
        }
    }
    None
}

// ---- instance variables ------------------------------------------------------------
fn iv_table_class(v: Value) -> Value {
    real_class(hdr(v).class)
}
/// Index of ivar `name` for objects of `cls`, allocating one.
pub fn iv_index(cls: Value, name: Value) -> u32 {
    let d = cdata(cls);
    if let Some(&i) = d.iv_index.get(&name.0) {
        return i;
    }
    let i = d.iv_names.len() as u32;
    d.iv_names.push(name.0);
    d.iv_index.insert(name.0, i);
    i
}
/// Ivar cache key of heap value `v`: its class for plain objects, class|1
/// for other kinds (compiled inline ivar access only handles plain objects).
#[inline(always)]
pub fn ivar_cache_key(v: Value) -> u64 {
    let h = hdr(v);
    if h.flags & KIND_MASK == Kind::Object as u64 { h.class.0 } else { h.class.0 | 1 }
}
/// Cached ivar read: `cache` = (key, idx+1) as in the SlotCache protocol.
#[inline]
pub fn ivar_get_cached(v: Value, name: Value, cache: &mut [u64; 2]) -> Value {
    if !has_ivars(v) {
        return Value::NIL;
    }
    let key = ivar_cache_key(v);
    if cache[0] != key || cache[1] == 0 {
        let i = iv_index(real_class(hdr(v).class), name);
        *cache = [key, i as u64 + 1];
    }
    match ivar_slot(v, (cache[1] - 1) as usize) {
        Some(x) if !x.is_undef() => *x,
        _ => Value::NIL,
    }
}
/// Cached ivar write (no frozen check).
#[inline]
pub fn ivar_set_cached(v: Value, name: Value, val: Value, cache: &mut [u64; 2]) {
    let key = ivar_cache_key(v);
    if cache[0] != key || cache[1] == 0 {
        let i = iv_index(real_class(hdr(v).class), name);
        *cache = [key, i as u64 + 1];
    }
    ivar_set_idx(v, (cache[1] - 1) as usize, val);
}
/// Ivar slot `i` of `v` (inline slot or spill vector), `None` if never allocated.
#[inline]
pub fn ivar_slot(v: Value, i: usize) -> Option<&'static mut Value> {
    if is_moved(v) {
        return None;
    }
    let cap = obj_inline_cap(v);
    if i < cap {
        return Some(unsafe { &mut *obj_slots(v).add(i) });
    }
    let b = ivbuf_of(v);
    if !b.is_heap() || i - cap >= ivbuf_len(b) {
        return None;
    }
    Some(unsafe { &mut *ivbuf_slots(b).add(i - cap) })
}
fn ivar_count(v: Value) -> usize {
    let b = ivbuf_of(v);
    obj_inline_cap(v) + if b.is_heap() { ivbuf_len(b) } else { 0 }
}
fn has_ivars(v: Value) -> bool {
    v.is_heap() && kind_of_heap(v) != Kind::Env as u8 && kind_of_heap(v) != Kind::Internal as u8
}
pub fn ivar_get(v: Value, name: Value) -> Value {
    if !has_ivars(v) {
        return Value::NIL;
    }
    let x = match cdata(iv_table_class(v)).iv_index.get(&name.0) {
        Some(&i) => match ivar_slot(v, i as usize) {
            Some(x) if !x.is_undef() => *x,
            _ => Value::NIL,
        },
        None => Value::NIL,
    };
    if name == sym::IV_BT && x.is_heap() {
        // unrendered backtrace of a raise (exc.rs `bt_capture`)
        return crate::exc::bt_materialize(v, x);
    }
    x
}
pub fn ivar_defined(v: Value, name: Value) -> bool {
    if !has_ivars(v) {
        return false;
    }
    match cdata(iv_table_class(v)).iv_index.get(&name.0) {
        Some(&i) => ivar_slot(v, i as usize).is_some_and(|x| !x.is_undef()),
        None => false,
    }
}
/// Store without the frozen check (runtime-internal fields).
pub fn ivar_set_raw(v: Value, name: Value, val: Value) {
    let i = iv_index(iv_table_class(v), name) as usize;
    ivar_set_idx(v, i, val);
}
/// Barriered store into ivar slot `i` (allocating spill space as needed).
#[inline]
pub fn ivar_set_idx(v: Value, i: usize, val: Value) {
    let cap = obj_inline_cap(v);
    if i < cap {
        unsafe { *obj_slots(v).add(i) = val };
    } else {
        let j = i - cap;
        let mut b = ivbuf_of(v);
        if !b.is_heap() || ivbuf_len(b) <= j {
            let n = if b.is_heap() { ivbuf_len(b) } else { 0 };
            b = ivbuf_grow(b, (j + 1).max(n * 2).max(4));
            set_ivbuf(v, b);
        }
        unsafe { *ivbuf_slots(b).add(j) = val };
        // the spill buffer is its own GC object: barrier on it, not on `v`
        wb(b, val);
        return;
    }
    wb(v, val);
}
pub fn ivar_set(th: &mut Thread, v: Value, name: Value, val: Value) -> R<()> {
    if is_frozen(v) {
        return Err(raise_frozen(th, v));
    }
    ivar_set_raw(v, name, val);
    Ok(())
}
/// Visible (`@`-prefixed) instance variables in definition order.
pub fn ivar_list(v: Value) -> Vec<(Value, Value)> {
    let mut out = Vec::new();
    if !has_ivars(v) {
        return out;
    }
    let d = cdata(iv_table_class(v));
    for i in 0..ivar_count(v) {
        let x = match ivar_slot(v, i) {
            Some(x) if !x.is_undef() => *x,
            _ => continue,
        };
        let Some(&n) = d.iv_names.get(i) else { continue };
        let n = Value(n);
        if sym_bytes(n).first() == Some(&b'@') {
            out.push((n, x));
        }
    }
    out
}
pub fn ivar_remove(v: Value, name: Value) -> Option<Value> {
    if !ivar_defined(v, name) {
        return None;
    }
    let old = ivar_get(v, name);
    let i = cdata(iv_table_class(v)).iv_index[&name.0] as usize;
    if let Some(x) = ivar_slot(v, i) {
        *x = Value::UNDEF;
    }
    Some(old)
}
/// Copies ivars (dup/clone).
pub fn ivar_copy(dst: Value, src: Value) {
    if !has_ivars(src) || !has_ivars(dst) {
        return;
    }
    let sd = cdata(iv_table_class(src));
    for i in 0..ivar_count(src) {
        let x = match ivar_slot(src, i) {
            Some(x) if !x.is_undef() => *x,
            _ => continue,
        };
        if let Some(&n) = sd.iv_names.get(i) {
            ivar_set_raw(dst, Value(n), x);
        }
    }
}

// ---- class variables ---------------------------------------------------------------
pub fn cvar_lookup(c: Value, name: Value) -> Option<(Value, Value)> {
    let c = if cdata(c).singleton && is_class_or_module(cdata(c).attached) { cdata(c).attached } else { c };
    for &a in ancestors(c) {
        if let Some(&v) = cdata(a).cvars.get(&name.0) {
            return Some((a, v));
        }
    }
    None
}
/// cvar_lookup plus CRuby's overtaken check: the variable found first (nearest) must be
/// the one of the farthest ancestor that has it, else RuntimeError.
pub fn cvar_lookup_checked(th: &mut Thread, c: Value, name: Value) -> R<Option<(Value, Value)>> {
    let c = if cdata(c).singleton && is_class_or_module(cdata(c).attached) { cdata(c).attached } else { c };
    let mut front = None;
    let mut target = None;
    for &a in ancestors(c) {
        if let Some(&v) = cdata(a).cvars.get(&name.0) {
            if front.is_none() {
                front = Some((a, v));
            }
            target = Some(a);
        }
    }
    if let (Some((f, _)), Some(t)) = (front, target) {
        if f != t {
            let msg = format!("class variable {} of {} is overtaken by {}", sym_str(name), class_name(f), class_name(t));
            if !cdata(f).is_module {
                cdata(f).cvars.remove(&name.0);
            }
            return Err(th.raise(vm().c.runtime_error, msg));
        }
    }
    Ok(front)
}
pub fn cvar_set(c: Value, name: Value, val: Value) {
    let c = if cdata(c).singleton && is_class_or_module(cdata(c).attached) { cdata(c).attached } else { c };
    let target = cvar_lookup(c, name).map(|x| x.0).unwrap_or(c);
    cdata(target).cvars.insert(name.0, val);
    wb(target, val);
}

// ---- lexical refinements -------------------------------------------------------
// `using` gives the scope a new cref; the refinements active in a cref live in a side
// table (cref address -> flat Array `[target0, refinement0, ...]`, activation order).
// Every such cref and its Array are also kept in the hidden Array
// `BasicObject.__refcrefs`, so they stay alive (the collector does not move objects)
// and an address in the table can never be reused by another cref.
/// Set once `Module#refine` or `using` ran: dispatch consults call-site refinements
/// only after that (zero cost for programs that never use refinements).
pub static REFINEMENTS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CREF_REFS: std::sync::Mutex<Option<FxHashMap<u64, u64>>> = std::sync::Mutex::new(None);
#[inline]
pub fn refinements_on() -> bool {
    REFINEMENTS_ON.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn refinements_enable() {
    REFINEMENTS_ON.store(true, std::sync::atomic::Ordering::Relaxed);
}
/// Active refinements of a cref (nil when none).
pub fn cref_refs(cref: Value) -> Value {
    if !refinements_on() || !cref.is_heap() {
        return Value::NIL;
    }
    // nested scopes (class bodies, Module.new/class_eval/instance_exec blocks) see
    // the refinements of the enclosing scope: walk the parent chain
    let g = CREF_REFS.lock().unwrap();
    let Some(m) = g.as_ref() else { return Value::NIL };
    let mut c = cref;
    while c.is_heap() && is_internal(c, INT_CREF) {
        if let Some(&r) = m.get(&c.0) {
            return Value(r);
        }
        c = rcref(c).parent;
    }
    Value::NIL
}
/// Records `refs` (flat Array, see above) as the refinements of `cref`.
pub fn cref_set_refs(cref: Value, refs: Value) {
    refinements_enable();
    let holder = vm().c.basic_object;
    let key = intern("__refcrefs");
    let mut keep = ivar_get(holder, key);
    if !is_array(keep) {
        keep = ary_new(vec![]);
        ivar_set_raw(holder, key, keep);
    }
    ary_push(keep, cref);
    ary_push(keep, refs);
    CREF_REFS.lock().unwrap().get_or_insert_with(FxHashMap::default).insert(cref.0, refs.0);
    vm().method_serial += 1;
    crate::assume::all_changed();
}
/// Refined class/module of a `Refinement` module (hidden ivar `__target`).
pub fn refinement_target(m: Value) -> Option<Value> {
    if !refinements_on() || !m.is_heap() || !is_class_or_module(m) {
        return None;
    }
    let t = ivar_get(m, intern("__target"));
    if t.is_heap() { Some(t) } else { None }
}
/// (target, refinement) pairs defined by module `m` and its ancestors (ancestors
/// first, so descendants override them), appended to `out`.
pub fn refinement_pairs(m: Value, out: &mut Vec<Value>) {
    for &anc in ancestors(m).to_vec().iter().rev() {
        let l = ivar_get(anc, intern("__refinements"));
        if is_array(l) {
            for pair in ary_ref(l).to_vec() {
                out.push(ary_ref(pair)[0]);
                out.push(ary_ref(pair)[1]);
            }
        }
    }
}
/// The flat pair list of `refs`; a pair `(true, m)` (scope of a refine block) stands
/// for every refinement module `m` defines at lookup time.
pub fn expand_refs(refs: Value) -> Vec<Value> {
    let r = ary_ref(refs).to_vec();
    if !r.iter().step_by(2).any(|&t| t == Value::TRUE) {
        return r;
    }
    let mut out = Vec::with_capacity(r.len());
    for p in r.chunks(2) {
        if p.len() == 2 && p[0] == Value::TRUE {
            refinement_pairs(p[1], &mut out);
        } else {
            out.extend_from_slice(p);
        }
    }
    out
}
/// Method lookup at a call site whose scope activated `refs`: for each ancestor of
/// `c`, the active refinements of that ancestor (latest activation first; the
/// refinement, then the modules it includes) come before the ancestor's own table.
pub fn find_method_refined(c: Value, name: Value, refs: Value) -> Option<Value> {
    let r = expand_refs(refs);
    let anc: Vec<Value> = ancestors(c).to_vec();
    for a in anc {
        let mut i = r.len() & !1;
        while i >= 2 {
            i -= 2;
            if r[i] == a {
                let ranc: Vec<Value> = ancestors(r[i + 1]).to_vec();
                for m in ranc {
                    if let Some(&me) = cdata(m).mtable.get(&name.0) {
                        return if rme(me).kind == MeKind::Undef { None } else { Some(me) };
                    }
                }
            }
        }
        if let Some(&me) = cdata(a).mtable.get(&name.0) {
            return if rme(me).kind == MeKind::Undef { None } else { Some(me) };
        }
    }
    None
}
