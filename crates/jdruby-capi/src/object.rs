//! Types, classes/modules, constants, variables, generic object operations
//! and exceptions.
use crate::jmp::{ok, raise, raise_exc, throw};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_char, c_int, c_long, c_void};

// ---- types ------------------------------------------------------------------------
pub const T_NONE: c_int = 0x00;
pub const T_OBJECT: c_int = 0x01;
pub const T_CLASS: c_int = 0x02;
pub const T_MODULE: c_int = 0x03;
pub const T_FLOAT: c_int = 0x04;
pub const T_STRING: c_int = 0x05;
pub const T_REGEXP: c_int = 0x06;
pub const T_ARRAY: c_int = 0x07;
pub const T_HASH: c_int = 0x08;
pub const T_STRUCT: c_int = 0x09;
pub const T_BIGNUM: c_int = 0x0a;
pub const T_FILE: c_int = 0x0b;
pub const T_DATA: c_int = 0x0c;
pub const T_MATCH: c_int = 0x0d;
pub const T_COMPLEX: c_int = 0x0e;
pub const T_RATIONAL: c_int = 0x0f;
pub const T_NIL: c_int = 0x11;
pub const T_TRUE: c_int = 0x12;
pub const T_FALSE: c_int = 0x13;
pub const T_SYMBOL: c_int = 0x14;
pub const T_FIXNUM: c_int = 0x15;
pub const T_UNDEF: c_int = 0x16;
pub const T_IMEMO: c_int = 0x1a;
pub const T_ICLASS: c_int = 0x1c;

pub fn type_of(v: Value) -> c_int {
    if v.is_fixnum() {
        return T_FIXNUM;
    }
    if v.is_flonum() {
        return T_FLOAT;
    }
    if v.is_static_sym() {
        return T_SYMBOL;
    }
    match v.0 {
        0x00 => return T_FALSE,
        0x04 => return T_NIL,
        0x14 => return T_TRUE,
        0x24 => return T_UNDEF,
        _ => {}
    }
    if !v.is_heap() {
        return T_NONE;
    }
    let k = kind_of_heap(v);
    match k {
        k if k == Kind::Object as u8 || k == Kind::Exception as u8 => T_OBJECT,
        k if k == Kind::Class as u8 => T_CLASS,
        k if k == Kind::Module as u8 => T_MODULE,
        k if k == Kind::IClass as u8 => T_ICLASS,
        k if k == Kind::String as u8 => T_STRING,
        k if k == Kind::Symbol as u8 => T_SYMBOL,
        k if k == Kind::Array as u8 => T_ARRAY,
        k if k == Kind::Hash as u8 => T_HASH,
        k if k == Kind::Float as u8 => T_FLOAT,
        k if k == Kind::Bignum as u8 => T_BIGNUM,
        k if k == Kind::Range as u8 || k == Kind::Struct as u8 => T_STRUCT,
        k if k == Kind::Regexp as u8 => T_REGEXP,
        k if k == Kind::MatchData as u8 => T_MATCH,
        k if k == Kind::Rational as u8 => T_RATIONAL,
        k if k == Kind::Complex as u8 => T_COMPLEX,
        // Dir and StringIO share the VM's IO tag but have no rb_io_t.
        k if k == Kind::Io as u8 => if vm().hooks.io_descriptor.and_then(|get| get(v)).is_some() { T_FILE } else { T_DATA },
        k if k == Kind::Internal as u8 || k == Kind::Env as u8 => T_IMEMO,
        _ => T_DATA,
    }
}
pub fn type_desc(v: Value) -> String {
    match v.0 {
        0x00 => "false".into(),
        0x04 => "nil".into(),
        0x14 => "true".into(),
        _ => {
            if v.is_fixnum() {
                "Integer".into()
            } else if v.is_static_sym() {
                "Symbol".into()
            } else {
                class_name(obj_class(v))
            }
        }
    }
}
fn type_name(t: c_int) -> &'static str {
    match t {
        T_OBJECT => "Object",
        T_CLASS => "Class",
        T_MODULE => "Module",
        T_FLOAT => "Float",
        T_STRING => "String",
        T_REGEXP => "Regexp",
        T_ARRAY => "Array",
        T_HASH => "Hash",
        T_STRUCT => "Struct",
        T_BIGNUM | T_FIXNUM => "Integer",
        T_FILE => "File",
        T_DATA => "Data",
        T_MATCH => "MatchData",
        T_COMPLEX => "Complex",
        T_RATIONAL => "Rational",
        T_NIL => "nil",
        T_TRUE => "true",
        T_FALSE => "false",
        T_SYMBOL => "Symbol",
        _ => "unknown",
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_type(v: Value) -> c_int {
    type_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_type(v: Value, t: c_int) {
    let got = type_of(v);
    let okk = got == t || (t == T_DATA && got == T_DATA) || (t == T_FIXNUM && got == T_FIXNUM) || (t == T_OBJECT && got == T_OBJECT);
    if !okk {
        raise(vm().c.type_error, &format!("wrong argument type {} (expected {})", type_desc(v), type_name(t)));
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_unexpected_type(v: Value, t: c_int) -> ! {
    raise(vm().c.type_error, &format!("wrong argument type {} (expected {})", type_desc(v), type_name(t)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_special_const_class(v: Value) -> Value {
    class_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_of(v: Value) -> Value {
    class_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rbasic_class(v: Value) -> Value {
    if v.is_heap() { hdr(v).class } else { class_of(v) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_obj_frozen(v: Value) -> c_int {
    (!v.is_heap() || is_frozen(v)) as c_int
}

// ---- classes / modules ------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_define_class(name: *const c_char, sup: Value) -> Value {
    rb_define_class_under(vm().c.object, name, sup)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_class_under(outer: Value, name: *const c_char, sup: Value) -> Value {
    let n = cstr(name);
    if let Some(c) = const_get_own(outer, intern(n)) {
        if !is_class(c) {
            raise(vm().c.type_error, &format!("{n} is not a class ({})", type_desc(c)));
        }
        if superclass_real(c) != sup {
            raise(vm().c.type_error, &format!("superclass mismatch for class {n}"));
        }
        return c;
    }
    let c = define_class_under(outer, n, sup);
    // inherited hook
    let _ = call(th(), sup, intern("inherited"), &[c]);
    if th().exception_pending() {
        throw();
    }
    c
}
fn superclass_real(c: Value) -> Value {
    let mut s = superclass_of(c);
    while s.is_heap() && is_kind(s, Kind::IClass) {
        s = superclass_of(s);
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_class_id_under(outer: Value, id: ID, sup: Value) -> Value {
    let n = crate::string::rb_id2name(id);
    rb_define_class_under(outer, n, sup)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_class_id(_id: ID, sup: Value) -> Value {
    class_new(sup)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_module(name: *const c_char) -> Value {
    rb_define_module_under(vm().c.object, name)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_module_under(outer: Value, name: *const c_char) -> Value {
    let n = cstr(name);
    if let Some(c) = const_get_own(outer, intern(n)) {
        if !is_module(c) {
            raise(vm().c.type_error, &format!("{n} is not a module ({})", type_desc(c)));
        }
        return c;
    }
    define_module_under(outer, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_module_id_under(outer: Value, id: ID) -> Value {
    rb_define_module_under(outer, crate::string::rb_id2name(id))
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_module_id(_id: ID) -> Value {
    module_new()
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_new(sup: Value) -> Value {
    class_new(sup)
}
#[no_mangle]
pub unsafe extern "C" fn rb_module_new() -> Value {
    module_new()
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_inherited(sup: Value, c: Value) -> Value {
    ok(call(th(), sup, intern("inherited"), &[c]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_include_module(c: Value, m: Value) {
    ok(call(th(), c, intern("include"), &[m]));
}
#[no_mangle]
pub unsafe extern "C" fn rb_extend_object(o: Value, m: Value) {
    ok(extend_object(th(), o, m));
}
#[no_mangle]
pub unsafe extern "C" fn rb_prepend_module(c: Value, m: Value) {
    ok(call(th(), c, intern("prepend"), &[m]));
}
#[no_mangle]
pub unsafe extern "C" fn rb_singleton_class(o: Value) -> Value {
    ok(singleton_class(th(), o))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_name(c: Value) -> Value {
    str_from(class_name(c))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_path(c: Value) -> Value {
    str_from(class_name(c))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_path_cached(c: Value) -> Value {
    match class_name_opt(c) {
        Some(n) => str_from(n),
        None => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_name(c: Value) -> Value {
    rb_class_path_cached(c)
}
#[no_mangle]
pub unsafe extern "C" fn rb_class2name(c: Value) -> *const c_char {
    let id = sym2id(intern(&class_name(real_class(c))));
    crate::string::rb_id2name(id)
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_classname(o: Value) -> *const c_char {
    rb_class2name(obj_class(o))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_superclass(c: Value) -> Value {
    let s = superclass_real(c);
    if s.is_heap() { s } else { Value::NIL }
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_get_superclass(c: Value) -> Value {
    rb_class_superclass(c)
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_real(c: Value) -> Value {
    real_class(c)
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_class(o: Value) -> Value {
    obj_class(o)
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_ancestors(c: Value) -> Value {
    ok(call(th(), c, intern("ancestors"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_inherited_p(a: Value, b: Value) -> Value {
    ok(call(th(), a, intern("<="), &[b]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_include_p(c: Value, m: Value) -> Value {
    Value::from_bool(class_includes(c, m))
}
#[no_mangle]
pub unsafe extern "C" fn rb_path2class(path: *const c_char) -> Value {
    let p = cstr(path);
    match path_lookup(p) {
        Some(c) if is_class_or_module(c) => c,
        Some(_) => raise(vm().c.type_error, &format!("{p} does not refer to class/module")),
        None => raise(vm().c.argument_error, &format!("undefined class/module {p}")),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_path_to_class(path: Value) -> Value {
    let s = std::ffi::CString::new(str_lossy(path)).unwrap_or_default();
    rb_path2class(s.as_ptr())
}

// ---- constants -----------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_const_get(c: Value, id: ID) -> Value {
    ok(call(th(), c, intern("const_get"), &[id2sym(id)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_get_at(c: Value, id: ID) -> Value {
    ok(call(th(), c, intern("const_get"), &[id2sym(id), Value::FALSE]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_get_from(c: Value, id: ID) -> Value {
    rb_const_get(c, id)
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_set(c: Value, id: ID, v: Value) {
    const_set(c, id2sym(id), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_defined(c: Value, id: ID) -> c_int {
    // CRuby returns Qtrue (0x14) cast to int
    if ok(call(th(), c, intern("const_defined?"), &[id2sym(id)])).truthy() { Value::TRUE.0 as c_int } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_defined_at(c: Value, id: ID) -> c_int {
    if ok(call(th(), c, intern("const_defined?"), &[id2sym(id), Value::FALSE])).truthy() { Value::TRUE.0 as c_int } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_defined_from(c: Value, id: ID) -> c_int {
    rb_const_defined(c, id)
}
#[no_mangle]
pub unsafe extern "C" fn rb_const_remove(c: Value, id: ID) -> Value {
    ok(call(th(), c, intern("remove_const"), &[id2sym(id)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_const(c: Value, name: *const c_char, v: Value) {
    let n = cstr(name);
    if !n.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase()) {
        raise(vm().c.name_error, &format!("wrong constant name {n}"));
    }
    const_set(c, intern(n), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_global_const(name: *const c_char, v: Value) {
    rb_define_const(vm().c.object, name, v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_deprecate_constant(_c: Value, _name: *const c_char) {}

// ---- instance / class / global variables ------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_ivar_get(o: Value, id: ID) -> Value {
    ivar_get(o, id2sym(id))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ivar_set(o: Value, id: ID, v: Value) -> Value {
    ok(ivar_set(th(), o, id2sym(id), v));
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_ivar_defined(o: Value, id: ID) -> Value {
    Value::from_bool(ivar_defined(o, id2sym(id)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ivar_foreach(o: Value, f: *const c_void, arg: usize) {
    for (k, v) in ivar_list(o) {
        let r = crate::jmp::catch(|| {
            let g: unsafe extern "C" fn(ID, Value, usize) -> c_int = std::mem::transmute(f);
            Value::fixnum(g(sym2id(k), v, arg) as i64)
        });
        match r {
            Err(_) => throw(),
            Ok(x) if x.as_fixnum() == 1 => break,
            _ => {}
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ivar_count(o: Value) -> usize {
    ivar_list(o).len()
}
#[no_mangle]
pub unsafe extern "C" fn rb_attr_get(o: Value, id: ID) -> Value {
    ivar_get(o, id2sym(id))
}
fn iv_name(name: *const c_char) -> Value {
    // CRuby rb_iv_get/set: rb_intern(name) as given; a name without '@' is a hidden
    // ivar shared with rb_ivar_get(rb_intern(name)) (sqlite3 "-aggregators"). compat5
    intern(unsafe { cstr(name) })
}
#[no_mangle]
pub unsafe extern "C" fn rb_iv_get(o: Value, name: *const c_char) -> Value {
    ivar_get(o, iv_name(name))
}
#[no_mangle]
pub unsafe extern "C" fn rb_iv_set(o: Value, name: *const c_char, v: Value) -> Value {
    ok(ivar_set(th(), o, iv_name(name), v));
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_instance_variables(o: Value) -> Value {
    ary_new(ivar_list(o).into_iter().map(|p| p.0).collect())
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_remove_instance_variable(o: Value, name: Value) -> Value {
    ok(call(th(), o, intern("remove_instance_variable"), &[name]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_cvar_get(c: Value, id: ID) -> Value {
    ok(call(th(), c, intern("class_variable_get"), &[id2sym(id)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_cvar_set(c: Value, id: ID, v: Value) {
    cvar_set(c, id2sym(id), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_cvar_defined(c: Value, id: ID) -> Value {
    Value::from_bool(cvar_lookup(c, id2sym(id)).is_some())
}
fn cv_name(name: *const c_char) -> Value {
    let n = unsafe { cstr(name) };
    if n.starts_with("@@") { intern(n) } else { intern(&format!("@@{n}")) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_cv_get(c: Value, name: *const c_char) -> Value {
    rb_cvar_get(c, sym2id(cv_name(name)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_cv_set(c: Value, name: *const c_char, v: Value) {
    cvar_set(c, cv_name(name), v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_class_variable(c: Value, name: *const c_char, v: Value) {
    rb_cv_set(c, name, v)
}
fn gv_name(name: *const c_char) -> Value {
    let n = unsafe { cstr(name) };
    if n.starts_with('$') { intern(n) } else { intern(&format!("${n}")) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_gv_get(name: *const c_char) -> Value {
    ok(gvar_get(th(), gv_name(name)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_gv_set(name: *const c_char, v: Value) -> Value {
    ok(gvar_set(th(), gv_name(name), v));
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_gvar_get(id: ID) -> Value {
    ok(gvar_get(th(), id2sym(id)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_gvar_set(id: ID, v: Value) -> Value {
    ok(gvar_set(th(), id2sym(id), v));
    v
}
/// C globals bound to Ruby globals: the Ruby side reads/writes the C slot.
static mut VARS: Vec<(Value, *mut Value, bool)> = Vec::new();
fn var_slot(th: &mut Thread) -> Option<(*mut Value, bool)> {
    // the runtime getter has no name argument: find the variable being
    // accessed through the current gvar name stashed by the trampolines
    let _ = th;
    unsafe { CUR_VAR.map(|i| (VARS[i].1, VARS[i].2)) }
}
static mut CUR_VAR: Option<usize> = None;
macro_rules! var_accessors {
    ($($get:ident $set:ident $i:literal),*) => {
        $(
            fn $get(th: &mut Thread) -> R {
                unsafe { CUR_VAR = Some($i) };
                Ok(var_slot(th).map(|(p, _)| unsafe { *p }).unwrap_or(Value::NIL))
            }
            fn $set(th: &mut Thread, v: Value) -> R<()> {
                unsafe { CUR_VAR = Some($i) };
                match var_slot(th) {
                    Some((_, true)) => {
                        let n = unsafe { VARS[$i].0 };
                        Err(th.raise(vm().c.name_error, format!("{} is a read-only variable", sym_str(n))))
                    }
                    Some((p, _)) => { unsafe { *p = v }; Ok(()) }
                    None => Ok(()),
                }
            }
        )*
        const VAR_FNS: &[(fn(&mut Thread) -> R, fn(&mut Thread, Value) -> R<()>)] = &[$(($get, $set)),*];
    };
}
var_accessors!(vg0 vs0 0, vg1 vs1 1, vg2 vs2 2, vg3 vs3 3, vg4 vs4 4, vg5 vs5 5, vg6 vs6 6, vg7 vs7 7,
               vg8 vs8 8, vg9 vs9 9, vg10 vs10 10, vg11 vs11 11, vg12 vs12 12, vg13 vs13 13, vg14 vs14 14, vg15 vs15 15);
unsafe fn define_var(name: *const c_char, p: *mut Value, ro: bool) {
    let n = gv_name(name);
    crate::data::rb_gc_register_address(p);
    let i = VARS.len();
    if i >= VAR_FNS.len() {
        // out of trampolines: plain global with the current value
        gvar_define(sym_str(n), *p, None, None);
        return;
    }
    VARS.push((n, p, ro));
    let (g, s) = VAR_FNS[i];
    gvar_define(sym_str(n), Value::NIL, Some(g), Some(s));
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_variable(name: *const c_char, p: *mut Value) {
    define_var(name, p, false)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_readonly_variable(name: *const c_char, p: *const Value) {
    define_var(name, p as *mut Value, true)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_hooked_variable(name: *const c_char, p: *mut Value, _g: *const c_void, _s: *const c_void) {
    define_var(name, p, false)
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_virtual_variable(name: *const c_char, _g: *const c_void, _s: *const c_void) {
    gvar_define(sym_str(gv_name(name)), Value::NIL, None, None);
}

// ---- generic object operations ------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_obj_is_kind_of(o: Value, c: Value) -> Value {
    Value::from_bool(is_a(o, c))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_is_instance_of(o: Value, c: Value) -> Value {
    Value::from_bool(obj_class(o) == c)
}
#[no_mangle]
pub unsafe extern "C" fn rb_respond_to(o: Value, id: ID) -> c_int {
    ok(call(th(), o, intern("respond_to?"), &[id2sym(id)])).truthy() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_respond_to(o: Value, id: ID, private: c_int) -> c_int {
    ok(call(th(), o, intern("respond_to?"), &[id2sym(id), Value::from_bool(private != 0)])).truthy() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_method_boundp(c: Value, id: ID, ex: c_int) -> c_int {
    match find_method(c, id2sym(id)) {
        Some(m) if rme(m).kind != MeKind::Undef => (ex == 0 || rme(m).visi == Visi::Public) as c_int,
        _ => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_method_arity(o: Value, id: ID) -> c_int {
    let m = ok(call(th(), o, intern("method"), &[id2sym(id)]));
    ok(call(th(), m, intern("arity"), &[])).as_fixnum() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_method_arity(c: Value, id: ID) -> c_int {
    let m = ok(call(th(), c, intern("instance_method"), &[id2sym(id)]));
    ok(call(th(), m, intern("arity"), &[])).as_fixnum() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_freeze(o: Value) -> Value {
    // CRuby sets the flag without dispatching: a C `freeze` method that ends with
    // rb_obj_freeze(self) (msgpack Factory_freeze) must not recurse into itself
    if o.is_heap() {
        freeze(o)
    } else {
        o
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_freeze_inline(o: Value) {
    if o.is_heap() {
        freeze(o);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_frozen_p(o: Value) -> Value {
    Value::from_bool(!o.is_heap() || is_frozen(o))
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_frozen(o: Value) {
    ok(check_frozen(th(), o));
}
#[no_mangle]
pub unsafe extern "C" fn rb_error_frozen_object(o: Value) -> ! {
    let _ = raise_frozen(th(), o);
    throw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_error_frozen(what: *const c_char) -> ! {
    raise(vm().c.frozen_error, &format!("can't modify frozen {}", cstr(what)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_dup(o: Value) -> Value {
    // Kernel#dup itself (allocate + initialize_copy), not an overriding C `dup` (recursion)
    let t = th();
    let m = ok(call(t, vm().c.kernel, intern("instance_method"), &[intern("dup")]));
    ok(call(t, m, intern("bind_call"), &[o]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_clone(o: Value) -> Value {
    let t = th();
    let m = ok(call(t, vm().c.kernel, intern("instance_method"), &[intern("clone")]));
    ok(call(t, m, intern("bind_call"), &[o]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_init_copy(o: Value, orig: Value) -> Value {
    if o == orig {
        return o;
    }
    ok(check_frozen(th(), o));
    if obj_class(o) != obj_class(orig) {
        raise(vm().c.type_error, "initialize_copy should take same class object");
    }
    o
}
#[no_mangle]
pub unsafe extern "C" fn rb_inspect(o: Value) -> Value {
    let s = ok(call(th(), o, intern("inspect"), &[]));
    if is_string(s) { s } else { ok(to_s(th(), s)) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_any_to_s(o: Value) -> Value {
    str_from(any_to_s(o))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_id(o: Value) -> Value {
    object_id(o)
}
#[no_mangle]
pub unsafe extern "C" fn rb_memory_id(o: Value) -> Value {
    object_id(o)
}
#[no_mangle]
pub unsafe extern "C" fn rb_equal(a: Value, b: Value) -> Value {
    Value::from_bool(a == b || ok(rb_eq(th(), a, b)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_eql(a: Value, b: Value) -> c_int {
    (a == b || ok(key_eql(th(), a, b))) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_equal(a: Value, b: Value) -> Value {
    Value::from_bool(a == b)
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_setup(o: Value, _klass: Value, _t: Value) -> Value {
    o
}
#[no_mangle]
pub unsafe extern "C" fn rb_extend_object_(o: Value, m: Value) {
    rb_extend_object(o, m)
}
#[no_mangle]
pub unsafe extern "C" fn rb_convert_type(v: Value, _t: c_int, tname: *const c_char, method: *const c_char) -> Value {
    let m = intern(cstr(method));
    match ok(call_opt(th(), v, m, &[])) {
        Some(r) => r,
        None => raise(vm().c.type_error, &format!("no implicit conversion of {} into {}", conv_desc(v), cstr(tname))),
    }
}
fn conv_desc(v: Value) -> String {
    match v.0 {
        0x00 => "false".into(),
        0x04 => "nil".into(),
        0x14 => "true".into(),
        _ => type_desc(v),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_convert_type(v: Value, t: c_int, _tname: *const c_char, method: *const c_char) -> Value {
    if type_of(v) == t {
        return v;
    }
    match ok(call_opt(th(), v, intern(cstr(method)), &[])) {
        Some(r) => r,
        None => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_is_fiber(v: Value) -> Value {
    Value::from_bool(v.is_heap() && is_kind(v, Kind::Fiber))
}

// ---- exceptions ---------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_exc_raise(e: Value) -> ! {
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_fatal(e: Value) -> ! {
    raise_exc(e)
}
/// `rb_raise` after the header formatted the message.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_raise_str(cls: Value, msg: Value) -> ! {
    let e = ok(call(th(), cls, intern("new"), &[msg]));
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_new(cls: Value, p: *const c_char, n: c_long) -> Value {
    let m = crate::string::rb_utf8_str_new(p, n);
    ok(call(th(), cls, intern("new"), &[m]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_new_cstr(cls: Value, p: *const c_char) -> Value {
    rb_exc_new(cls, p, cbytes(p).len() as c_long)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_new_str(cls: Value, s: Value) -> Value {
    ok(call(th(), cls, intern("new"), &[s]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_new2(cls: Value, p: *const c_char) -> Value {
    rb_exc_new_cstr(cls, p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_new3(cls: Value, s: Value) -> Value {
    rb_exc_new_str(cls, s)
}
extern "C" {
    fn __errno_location() -> *mut c_int;
    fn strerror(e: c_int) -> *const c_char;
}
pub fn errno() -> c_int {
    unsafe { *__errno_location() }
}
#[no_mangle]
pub unsafe extern "C" fn rb_syserr_new(e: c_int, msg: *const c_char) -> Value {
    let m = if msg.is_null() { Value::NIL } else { str_new(cbytes(msg)) };
    rb_syserr_new_str(e, m)
}
#[no_mangle]
pub unsafe extern "C" fn rb_syserr_new_str(code: c_int, msg: Value) -> Value {
    let a = vec![msg, Value::fixnum(code as i64)];
    let e = ok(call(th(), vm().c.system_call_error, intern("new"), &a));
    // map to the Errno::EXXX subclass if the core did not
    if obj_class(e) == vm().c.system_call_error {
        let em = vm().c.errno;
        let errno_sym = intern("Errno");
        for (_, c) in cdata(em).consts.clone() {
            if is_class(c) && const_get_own(c, errno_sym) == Some(Value::fixnum(code as i64)) {
                return ok(call(th(), c, intern("new"), &a[..1]));
            }
        }
    }
    e
}
#[no_mangle]
pub unsafe extern "C" fn rb_syserr_fail(e: c_int, msg: *const c_char) -> ! {
    raise_exc(rb_syserr_new(e, msg))
}
#[no_mangle]
pub unsafe extern "C" fn rb_syserr_fail_str(e: c_int, msg: Value) -> ! {
    raise_exc(rb_syserr_new_str(e, msg))
}
#[no_mangle]
pub unsafe extern "C" fn rb_sys_fail(msg: *const c_char) -> ! {
    rb_syserr_fail(errno(), msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_sys_fail_str(msg: Value) -> ! {
    rb_syserr_fail_str(errno(), msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_sys_fail(_m: Value, msg: *const c_char) -> ! {
    rb_sys_fail(msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_syserr_fail(_m: Value, e: c_int, msg: *const c_char) -> ! {
    rb_syserr_fail(e, msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_readwrite_sys_fail(_w: c_int, msg: *const c_char) -> ! {
    rb_sys_fail(msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_readwrite_syserr_fail(_w: c_int, e: c_int, msg: *const c_char) -> ! {
    rb_syserr_fail(e, msg)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_strerror(e: c_int) -> *const c_char {
    strerror(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_notimplement() -> ! {
    raise(vm().c.not_implemented_error, &crate::method::not_implemented_message(th()))
}
#[no_mangle]
pub unsafe extern "C" fn rb_f_notimplement(_argc: c_int, _argv: *const Value, _obj: Value, _marker: Value) -> ! {
    rb_notimplement()
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_bug_str(msg: *const c_char) -> ! {
    eprintln!("[BUG] {}", cstr(msg));
    std::process::abort()
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_fatal_str(msg: *const c_char) -> ! {
    let e = exc_new(crate::rb_eFatal, cstr(msg));
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_warn_str(msg: Value, verbose_only: c_int) {
    let v = gvar_raw("$VERBOSE");
    if v.is_nil() || (verbose_only != 0 && !v.truthy()) {
        return;
    }
    let mut b = str_bytes(msg).clone();
    let (f, l) = current_location(th());
    let mut out = format!("{f}:{l}: warning: ").into_bytes();
    out.append(&mut b);
    out.push(b'\n');
    let s = str_new(&out);
    if call(th(), vm().c.warning, intern("warn"), &[s]).is_err() {
        th().clear_pending();
        write_stderr(&out);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_name_error_str(name: ID, msg: Value) -> ! {
    let e = ok(call(th(), vm().c.name_error, intern("new"), &[msg, id2sym(name)]));
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_frozen_error_str(recv: Value, msg: Value) -> ! {
    let e = exc_new(vm().c.frozen_error, &str_lossy(msg));
    ivar_set_raw(e, intern("@receiver"), recv);
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exc_set_message_(_e: Value, _m: Value) {}
#[no_mangle]
pub unsafe extern "C" fn rb_make_exception(argc: c_int, argv: *const Value) -> Value {
    let a = vals(argv, argc);
    match a.len() {
        0 => Value::NIL,
        1 if is_string(a[0]) => exc_new(vm().c.runtime_error, &str_lossy(a[0])),
        _ => ok(call(th(), a[0], intern("exception"), &a[1..])),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_exit(status: c_int) -> ! {
    let e = ok(call(th(), vm().c.system_exit, intern("new"), &[Value::fixnum(status as i64)]));
    raise_exc(e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_interrupt() -> ! {
    raise(vm().c.interrupt, "")
}
#[no_mangle]
pub unsafe extern "C" fn rb_backtrace() {
    for l in backtrace(th(), 0) {
        eprintln!("\tfrom {l}");
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_make_backtrace() -> Value {
    ary_new(backtrace(th(), 0).into_iter().map(str_from).collect())
}

// ---- FL_* user flags (side table; FL_FREEZE maps to the frozen bit) ----------------------
static mut FLAGS: Option<std::collections::HashMap<u64, u64>> = None;
const FL_FREEZE: u64 = 1 << 11;
#[no_mangle]
pub unsafe extern "C" fn rb_jd_fl_test(o: Value, f: u64) -> u64 {
    let mut r = FLAGS.as_ref().and_then(|m| m.get(&o.0)).copied().unwrap_or(0) & f;
    if f & FL_FREEZE != 0 && o.is_heap() && is_frozen(o) {
        r |= FL_FREEZE;
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_fl_set(o: Value, f: u64) {
    if f & FL_FREEZE != 0 && o.is_heap() {
        freeze(o);
    }
    *FLAGS.get_or_insert_with(Default::default).entry(o.0).or_insert(0) |= f & !FL_FREEZE;
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_fl_unset(o: Value, f: u64) {
    if let Some(m) = FLAGS.as_mut() {
        if let Some(x) = m.get_mut(&o.0) {
            *x &= !f;
        }
    }
}
