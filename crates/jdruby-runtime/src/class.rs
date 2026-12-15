//! Classes and modules: creation, singleton classes, include/prepend/extend,
//! ancestors (MRO), method tables, method lookup caches, constants, instance,
//! class variables, and the ergonomic builtin registration API (`def`...).
use crate::fx::{FxHashMap, FxHashSet};
use crate::*;
use jdruby_gc::Visitor;

pub type AllocFn = fn(&mut Thread, Value) -> R;

#[repr(C)]
pub struct RClass {
    pub b: RBasic,
    pub d: *mut ClassData,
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
    pub autoload: FxHashMap<u64, String>,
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
}

impl ClassData {
    pub(crate) fn trace(&mut self, v: &mut Visitor) {
        v.visit_value(self.superclass);
        v.visit_value(self.attached);
        v.visit_value(self.lexical_parent);
        for x in self.mtable.values().chain(self.consts.values()).chain(self.cvars.values()) {
            v.visit_value(*x);
        }
        for x in self.includes.iter().chain(self.prepends.iter()).chain(self.anc.iter()).chain(self.subclasses.iter()) {
            v.visit_value(*x);
        }
        for x in self.mcache.values() {
            v.visit_value(*x);
        }
        v.visit_value(self.init_me);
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
    h.flags |= FL_SINGLETON;
    wb(obj, sc);
    vm.hier_serial += 1;
    vm.method_serial += 1;
    Some(sc)
}

pub fn singleton_class(th: &mut Thread, obj: Value) -> R {
    match singleton_class_of(obj) {
        Some(c) => Ok(c),
        None => Err(th.raise(vm().c.type_error, "can't define singleton")),
    }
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
/// The module part of an MRO. A module reachable twice keeps its LAST position: CRuby's
/// include inserts M's chain after the class but skips modules already in it, so
/// `include Behavior` (which includes Dom) then `include AD` (which includes Dom too)
/// gives [C, AD, Behavior, Dom], and re-including an included module changes nothing.
fn mro_module(m: Value, out: &mut Vec<Value>, skip: &[Value]) {
    let mut all = Vec::new();
    mro_collect(m, &mut all, skip);
    let mut seg: Vec<Value> = Vec::with_capacity(all.len());
    for &x in all.iter().rev() {
        if !seg.contains(&x) && !out.contains(&x) {
            seg.push(x);
        }
    }
    seg.reverse();
    out.extend(seg);
}
/// Method resolution order of `c` (cached; recomputed after any hierarchy change).
pub fn ancestors(c: Value) -> &'static [Value] {
    let serial = vm().hier_serial;
    let d = cdata(c);
    if d.anc_serial == serial && !d.anc.is_empty() {
        return &d.anc;
    }
    let mut out = Vec::new();
    if d.is_module {
        mro_module(c, &mut out, &[]);
    } else {
        let sup: &[Value] = if d.superclass.is_heap() { ancestors(d.superclass) } else { &[] };
        mro_module(c, &mut out, sup);
        out.extend_from_slice(sup);
    }
    let d = cdata(c);
    d.anc = out;
    d.anc_serial = serial;
    remember_obj(c);
    &d.anc
}
pub fn class_includes(c: Value, m: Value) -> bool {
    ancestors(c).contains(&m)
}
pub fn is_a(obj: Value, c: Value) -> bool {
    let k = class_of(obj);
    k == c || class_includes(k, c)
}
fn hier_changed() {
    let vm = vm();
    vm.hier_serial += 1;
    vm.method_serial += 1;
    vm.const_serial += 1;
    crate::assume::all_changed();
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
    hier_changed();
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
    hier_changed();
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
    m.meta = o.meta;
    m.cref = o.cref;
    m.extra = o.extra;
    v
}
/// Installs a method entry in `c`'s own table.
pub fn add_method(c: Value, name: Value, me: Value) {
    let vm = vm();
    cdata(c).mtable.insert(name.0, me);
    wb(c, me);
    vm.method_serial += 1;
    crate::assume::method_added(name, me);
    // a method of a refinement counts as a redefinition of the refined class's
    // operator (inline fast paths do not know about refinements); restoring
    // the builtin entry (alias back) clears the bit again (assume::op_state)
    let rt = refinement_target(c);
    let c = rt.unwrap_or(c);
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

/// Looks up `name` along the ancestors of `c`. Returns the method entry or
/// `None` (also for undefined methods).
pub fn find_method(c: Value, name: Value) -> Option<Value> {
    let serial = vm().method_serial;
    let d = cdata(c);
    if d.mcache_serial != serial {
        d.mcache.clear();
        d.mcache_serial = serial;
    } else if let Some(&m) = d.mcache.get(&name.0) {
        return if m == Value::FALSE { None } else { Some(m) };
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
    let mut i = anc.iter().position(|&a| a == after)? + 1;
    while i < anc.len() {
        if let Some(&m) = cdata(anc[i]).mtable.get(&name.0) {
            if rme(m).kind == MeKind::Undef {
                return None;
            }
            return Some(m);
        }
        i += 1;
    }
    None
}
pub fn respond_to(v: Value, name: Value, include_private: bool) -> bool {
    match find_method(class_of(v), name) {
        Some(m) => include_private || rme(m).visi == Visi::Public,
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
    let me = match find_method(c, old) {
        Some(m) => m,
        None => {
            let c2 = if let Some(t) = refinement_target(c) { Some(t) } else if cdata(c).is_module { Some(vm().c.object) } else { None };
            match c2.and_then(|o| find_method(o, old)) {
                Some(m) => m,
                None => return Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(old), if cdata(c).is_module { "module" } else { "class" }, class_name(c)), old, c)),
            }
        }
    };
    let m = me_dup(me);
    rme(m).name = new;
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
        let m = me_dup(me);
        rme(m).visi = visi;
        add_method(c, name, m);
    }
    Ok(())
}

// ---- constants -------------------------------------------------------------------
pub fn const_get_own(c: Value, name: Value) -> Option<Value> {
    cdata(c).consts.get(&name.0).copied()
}
// Autoloads running right now: (owner class bits, constant name). The owner stays
// reachable through its constant table while its autoload entry exists.
// Third field: the thread running it (sched_current bits).
static AUTOLOADING: std::sync::Mutex<Vec<(u64, u64, u64)>> = std::sync::Mutex::new(Vec::new());
pub fn autoload_in_progress(owner: Value, name: Value) -> bool {
    AUTOLOADING.lock().unwrap().iter().any(|e| (e.0, e.1) == (owner.0, name.0))
}
/// The autoload of `owner::name` is running in another thread.
pub fn autoload_in_progress_elsewhere(owner: Value, name: Value) -> bool {
    let me = crate::sched::sched_current().0;
    AUTOLOADING.lock().unwrap().iter().any(|e| (e.0, e.1) == (owner.0, name.0) && e.2 != me)
}
/// An autoload for `name` is registered in `owner` and would still run: not in progress,
/// its feature neither provided nor being required (CRuby autoload_defined_p).
pub fn autoload_pending(owner: Value, name: Value) -> bool {
    match cdata(owner).autoload.get(&name.0) {
        Some(path) => !autoload_in_progress(owner, name) && !resolve_feature(path).is_some_and(|f| feature_provided(&f)),
        None => false,
    }
}
pub fn autoload_begin(owner: Value, name: Value) {
    AUTOLOADING.lock().unwrap().push((owner.0, name.0, crate::sched::sched_current().0));
}
pub fn autoload_end(owner: Value, name: Value) {
    let mut v = AUTOLOADING.lock().unwrap();
    if let Some(i) = v.iter().rposition(|&e| (e.0, e.1) == (owner.0, name.0)) {
        v.remove(i);
    }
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
    ivar_set_raw(val, intern("__tmpname"), if perm || !is_class_or_module(parent) { Value::NIL } else { Value::TRUE });
    let kids: Vec<(u64, Value)> = cdata(val).const_order.iter().filter_map(|k| cdata(val).consts.get(k).map(|v| (*k, *v))).collect();
    for (k, v) in kids {
        if v == val || !is_class_or_module(v) || cdata(v).singleton || cdata(v).lexical_parent != val || name_permanent(v) {
            continue;
        }
        let derived = match (&cdata(v).name, &old) {
            (Some(n), Some(o)) => n.starts_with(o.as_str()) && !n[o.len()..].contains(o.as_str()),
            (None, _) => true,
            _ => false,
        };
        if derived || perm {
            set_module_name_d(v, format!("{}::{}", full, sym_str(Value(k))), val, depth + 1);
        }
    }
}
/// Constant along the ancestors of `c` (then Object for modules).
pub fn const_lookup(c: Value, name: Value) -> Option<Value> {
    for &a in ancestors(c) {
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
    for &a in ancestors(c).iter() {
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
    let cap = obj_inline_cap(v);
    if i < cap {
        return Some(unsafe { &mut *obj_slots(v).add(i) });
    }
    let b = rbasic(v).ivars;
    if !b.is_heap() || i - cap >= ivbuf_len(b) {
        return None;
    }
    Some(unsafe { &mut *ivbuf_slots(b).add(i - cap) })
}
fn ivar_count(v: Value) -> usize {
    let b = rbasic(v).ivars;
    obj_inline_cap(v) + if b.is_heap() { ivbuf_len(b) } else { 0 }
}
fn has_ivars(v: Value) -> bool {
    v.is_heap() && kind_of_heap(v) != Kind::Env as u8 && kind_of_heap(v) != Kind::Internal as u8
}
pub fn ivar_get(v: Value, name: Value) -> Value {
    if !has_ivars(v) {
        return Value::NIL;
    }
    match cdata(iv_table_class(v)).iv_index.get(&name.0) {
        Some(&i) => match ivar_slot(v, i as usize) {
            Some(x) if !x.is_undef() => *x,
            _ => Value::NIL,
        },
        None => Value::NIL,
    }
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
        let mut b = rbasic(v).ivars;
        if !b.is_heap() || ivbuf_len(b) <= j {
            let n = if b.is_heap() { ivbuf_len(b) } else { 0 };
            b = ivbuf_grow(b, (j + 1).max(n * 2).max(4));
            rbasic(v).ivars = b;
            wb(v, b);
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
