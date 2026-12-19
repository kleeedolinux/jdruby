//! Module and Class.
use crate::util::*;
use jdruby_runtime::*;

fn caller_frame(th: &Thread) -> *mut Frame {
    let f = th.frame();
    if f.is_null() { f } else { unsafe { (*f).prev } }
}
fn kind_word(c: Value) -> &'static str {
    if cdata(c).is_module { "module" } else { "class" }
}

pub fn module_dup(_th: &mut Thread, v: Value) -> R {
    let d = cdata(v);
    let n = class_alloc(d.superclass, d.is_module);
    let nd = cdata(n);
    for (k, me) in d.mtable.clone() {
        let m = me_dup(me);
        rme(m).owner = n;
        wb(m, n);
        nd.mtable.insert(k, m);
    }
    nd.consts = d.consts.clone();
    nd.const_order = d.const_order.clone();
    nd.private_consts = d.private_consts.clone();
    nd.const_metadata = d.const_metadata.clone();
    nd.autoload = d.autoload.clone();
    nd.includes = d.includes.clone();
    nd.prepends = d.prepends.clone();
    nd.cvars = d.cvars.clone();
    nd.alloc = d.alloc;
    // rb_mod_init_copy: the singleton class (singleton methods, extended modules) is copied
    if hdr(v).flags & FL_SINGLETON != 0 {
        let sv = hdr(v).class;
        if let Some(sn) = jdruby_runtime::class::singleton_class_of(n) {
            let (sd, snd) = (cdata(sv), cdata(sn));
            for (k, me) in sd.mtable.clone() {
                let m = me_dup(me);
                rme(m).owner = sn;
                wb(m, sn);
                snd.mtable.insert(k, m);
            }
            snd.includes = sd.includes.clone();
            snd.prepends = sd.prepends.clone();
            for x in snd.includes.iter().chain(snd.prepends.iter()) {
                wb(sn, *x);
            }
            vm().hier_serial += 1;
        }
    }
    remember_obj(n);
    ivar_copy(n, v);
    vm().method_serial += 1;
    Ok(n)
}

fn m_name(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // the same frozen String while the name stays the same (CRuby caches it)
    Ok(match class_name_opt(s) {
        Some(n) => {
            let key = intern("__name_str");
            let c = ivar_get(s, key);
            if is_string(c) && rstr(c).s == n.as_bytes() {
                return Ok(c);
            }
            let v = freeze(str_from(n));
            ivar_set_raw(s, key, v);
            v
        }
        None => Value::NIL,
    })
}
fn m_set_temporary_name(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if jdruby_runtime::class::name_permanent(s) {
        return Err(th.raise(vm().c.runtime_error, "can't change permanent name"));
    }
    if a[0].is_nil() {
        let old = format!("{}::", class_name(s));
        for k in cdata(s).const_order.clone() {
            if let Some(&v) = cdata(s).consts.get(&k) {
                if is_class_or_module(v) && v != s && cdata(v).lexical_parent == s && cdata(v).name.as_deref().is_some_and(|n| n.starts_with(&old)) {
                    cdata(v).name = None;
                }
            }
        }
        cdata(s).name = None;
        ivar_set_raw(s, intern("__tmpname"), Value::NIL);
        return Ok(s);
    }
    let n = expect_str(th, a[0])?;
    let t = String::from_utf8_lossy(&rstr(n).s).into_owned();
    if t.is_empty() {
        return Err(th.arg_error("empty class/module name"));
    }
    let const_path = t.strip_prefix("::").unwrap_or(&t).split("::").all(|seg| {
        let mut cs = seg.chars();
        cs.next().is_some_and(|c| c.is_uppercase()) && cs.all(|c| c.is_alphanumeric() || c == '_' || !c.is_ascii())
    });
    if const_path {
        return Err(th.arg_error("the temporary name must not be a constant path to avoid confusion"));
    }
    jdruby_runtime::class::set_module_name(s, t, Value::NIL);
    Ok(s)
}
fn m_to_s(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if let Some(target) = refinement_target(s) {
        let owner = ivar_get(s, intern("__defined_at"));
        return Ok(str_from(format!("#<refinement:{}@{}>", class_name(target), class_name(owner))));
    }
    Ok(str_from(class_name(s)))
}
fn m_eqq(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(is_a(a[0], s)))
}
fn rel(th: &mut Thread, s: Value, o: Value) -> R<Option<std::cmp::Ordering>> {
    use std::cmp::Ordering::*;
    if !is_class_or_module(o) {
        return Err(th.type_error("compared with non class/module"));
    }
    if s == o {
        return Ok(Some(Equal));
    }
    if ancestors(s).contains(&o) {
        return Ok(Some(Less));
    }
    if ancestors(o).contains(&s) {
        return Ok(Some(Greater));
    }
    Ok(None)
}
fn m_lt(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(match rel(th, s, a[0])? {
        Some(o) => bool_v(o.is_lt()),
        None => Value::NIL,
    })
}
fn m_le(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(match rel(th, s, a[0])? {
        Some(o) => bool_v(o.is_le()),
        None => Value::NIL,
    })
}
fn m_gt(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(match rel(th, s, a[0])? {
        Some(o) => bool_v(o.is_gt()),
        None => Value::NIL,
    })
}
fn m_ge(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(match rel(th, s, a[0])? {
        Some(o) => bool_v(o.is_ge()),
        None => Value::NIL,
    })
}
fn m_cmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_class_or_module(a[0]) {
        return Ok(Value::NIL);
    }
    Ok(match rel(th, s, a[0])? {
        Some(o) => Value::fixnum(o as i64),
        None => Value::NIL,
    })
}
fn m_ancestors(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(ancestors(s).to_vec()))
}
fn m_include(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    for &m in a.iter().rev() {
        if !is_module(m) {
            return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
        }
        if refinement_target(m).is_some() {
            return Err(th.type_error("Cannot include refinement"));
        }
        call(th, m, intern("append_features"), &[s])?;
        call(th, m, sym::INCLUDED, &[s])?;
    }
    Ok(s)
}
fn m_append_features(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    crate::util::frozen_check(th, a[0])?; // compat11: rb_include_module checks the target first
    include_module(th, a[0], s)?;
    Ok(s)
}
fn m_prepend(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    for &m in a.iter().rev() {
        if refinement_target(m).is_some() {
            return Err(th.type_error("Cannot prepend refinement"));
        }
        if is_module(m) && (m == s || ancestors(m).contains(&s)) {
            return Err(th.arg_error("cyclic prepend detected"));
        }
        if !is_module(m) {
            return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
        }
        call(th, m, intern("prepend_features"), &[s])?;
        call(th, m, sym::PREPENDED, &[s])?;
    }
    Ok(s)
}
fn m_prepend_features(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_class_or_module(a[0]) {
        return Err(th.type_error(format!("wrong argument type {} (expected Class)", class_name(obj_class(a[0])))));
    }
    if !is_module(s) {
        return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(s)))));
    }
    if s == a[0] || ancestors(s).contains(&a[0]) {
        return Err(th.arg_error("cyclic prepend detected"));
    }
    prepend_module(th, a[0], s)?;
    Ok(s)
}
fn m_extend_object(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_frozen(th, a[0])?;
    extend_object(th, a[0], s)?;
    Ok(a[0])
}
fn m_include_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_module(a[0]) {
        return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(a[0])))));
    }
    Ok(bool_v(s != a[0] && ancestors(s).contains(&a[0])))
}
fn m_included_modules(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(ancestors(s).iter().copied().filter(|&m| is_module(m) && m != s).collect()))
}
fn instance_methods_of(s: Value, inherit: bool, want: &dyn Fn(Visi) -> bool) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let anc: Vec<Value> = if inherit { ancestors(s).to_vec() } else { vec![s] };
    for m in anc {
        let mut names: Vec<(u64, Value)> = cdata(m).mtable.iter().map(|(k, v)| (*k, *v)).collect();
        names.sort_by_key(|x| x.0);
        for (k, me) in names {
            if seen.insert(k) && rme(me).kind != MeKind::Undef && want(rme(me).visi) {
                out.push(Value(k));
            }
        }
    }
    ary_new(out)
}
fn m_instance_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if let Some(t) = refinement_target(s) {
        // a refinement lists the refined class's methods (plus its own)
        let own = instance_methods_of(s, false, &|v| v != Visi::Private);
        let all = instance_methods_of(t, a.is_empty() || a[0].truthy(), &|v| v != Visi::Private);
        let mut v = ary_ref(own).to_vec();
        for x in ary_ref(all).to_vec() {
            if !v.contains(&x) {
                v.push(x);
            }
        }
        return Ok(ary_new(v));
    }
    Ok(instance_methods_of(s, a.is_empty() || a[0].truthy(), &|v| v != Visi::Private))
}
fn m_public_instance_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(instance_methods_of(s, a.is_empty() || a[0].truthy(), &|v| v == Visi::Public))
}
fn m_private_instance_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(instance_methods_of(s, a.is_empty() || a[0].truthy(), &|v| v == Visi::Private))
}
fn m_undefined_instance_methods(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let v: Vec<Value> = cdata(s).mtable.values().filter(|m| rme(**m).kind == MeKind::Undef).map(|m| rme(*m).name).collect();
    Ok(ary_new(v))
}
fn m_protected_instance_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(instance_methods_of(s, a.is_empty() || a[0].truthy(), &|v| v == Visi::Protected))
}
fn method_defined(th: &mut Thread, s: Value, a: &[Value], want: &dyn Fn(Visi) -> bool) -> R {
    let n = expect_sym(th, a[0])?;
    let inherit = a.len() < 2 || a[1].truthy();
    let me = if inherit { find_method(s, n) } else { cdata(s).mtable.get(&n.0).copied().filter(|m| rme(*m).kind != MeKind::Undef) };
    Ok(bool_v(me.is_some_and(|m| method_implemented(m) && want(rme(m).visi))))
}
fn m_method_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    method_defined(th, s, a, &|v| v != Visi::Private)
}
fn m_public_method_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    method_defined(th, s, a, &|v| v == Visi::Public)
}
fn m_private_method_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    method_defined(th, s, a, &|v| v == Visi::Private)
}
fn m_protected_method_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    method_defined(th, s, a, &|v| v == Visi::Protected)
}
fn m_instance_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    crate::proc_::unbound_method_object(th, s, n)
}
/// compat11: public_instance_method rejects private and protected methods.
fn m_public_instance_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    if let Some(me) = find_method(s, n) {
        let v = rme(me).visi;
        if v != Visi::Public && rme(me).kind != MeKind::Undef {
            let w = if v == Visi::Private { "private" } else { "protected" };
            let kind = if cdata(s).is_module { "module" } else { "class" };
            return Err(raise_name_error(th, format!("method '{}' for {} '{}' is {}", sym_str(n), kind, class_name(s), w), n, s));
        }
    }
    crate::proc_::unbound_method_object(th, s, n)
}

/// `define_method(name, body = block)`.
pub fn define_method_impl(th: &mut Thread, cls: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let name = expect_sym(th, a[0])?;
    let body = if a.len() > 1 { a[1] } else { b };
    if body.is_nil() {
        if a.len() > 1 {
            return Err(th.type_error("wrong argument type NilClass (expected Proc/Method/UnboundMethod)"));
        }
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    check_frozen(th, cls)?;
    let cref = cref_of(caller_frame(th));
    let visi = if rcref(cref).klass == cls && !is_internal(unsafe { caller_frame(th).as_ref() }.map_or(Value::NIL, |f| f.data), INT_ME) { rcref(cref).visi } else { Visi::Public };
    let visi = if cls == vm().c.object && rcref(cref).parent.is_nil() { Visi::Public } else { visi };
    let visi = if matches!(sym_str(name), "initialize" | "initialize_copy" | "initialize_clone" | "initialize_dup" | "respond_to_missing?") { Visi::Private } else { visi };
    if !is_proc(body) {
        if let Some(m) = crate::proc_::method_entry_of(body) {
            let owner = rme(m).owner;
            if is_class_or_module(owner) && owner != cls && !ancestors(cls).contains(&owner) {
                if cdata(owner).singleton {
                    return Err(th.type_error("can't bind singleton method to a different class"));
                }
                if !cdata(owner).is_module {
                    return Err(th.type_error(format!("bind argument must be a subclass of {}", class_name(owner))));
                }
            }
        }
    }
    let me = if is_proc(body) {
        let p = proc_dup(body);
        rproc(p).lambda = true;
        rproc(p).from_method = true;
        let me = me_new(cls, name, MeKind::Bmethod, visi);
        rme(me).extra = p;
        wb(me, p);
        if !ivar_get(body, intern("__ractor_shareable")).truthy() {
            rme(me).ic[0] = current_ractor_id() as u64;
        }
        rme(me).arity = proc_arity(p);
        // Method#source_location of a define_method'd method = its block's (Minitest
        // Result.from; Rails::TestUnitReporter crashed on nil for some `test "..." do`)
        if rme(me).meta_raw.is_null() {
            rme(me).meta_raw = rproc(p).meta;
        }
        me
    } else if let Some(m) = crate::proc_::method_entry_of(body) {
        let me = me_dup(m);
        rme(me).name = name;
        rme(me).visi = visi;
        // a module's method copied into a class that does not include the module is
        // owned by that class (CRuby): `super` continues from cls (bootsnap ChangeObserver)
        let owner = rme(m).owner;
        if is_class_or_module(owner) && cdata(owner).is_module && owner != cls && !ancestors(cls).contains(&owner) {
            rme(me).owner = cls;
        }
        me
    } else {
        return Err(th.type_error(format!("wrong argument type {} (expected Proc/Method/UnboundMethod)", class_name(obj_class(body)))));
    };
    add_method(cls, name, me);
    if rcref(cref).module_func && rcref(cref).klass == cls {
        let sc = singleton_class(th, cls)?;
        let m2 = me_dup(me);
        rme(m2).visi = Visi::Public;
        add_method(sc, name, m2);
    }
    method_added_hook(th, cls, name)?;
    Ok(name)
}
/// CRuby rb_class_modify_check: a singleton class is frozen with its object, and the error
/// names the object (rspec-mocks "Cannot proxy frozen objects" relies on the FrozenError).
fn modify_check(th: &mut Thread, s: Value) -> R<()> {
    if cdata(s).singleton && !is_class_or_module(cdata(s).attached) && is_frozen(cdata(s).attached) {
        return Err(raise_frozen(th, cdata(s).attached));
    }
    check_frozen(th, s)
}
fn m_define_method(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    modify_check(th, s)?;
    define_method_impl(th, s, a, b)
}
fn m_alias_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // compat12: a broken String name raises EncodingError (rb_to_id)
    if is_string(a[0]) || !is_symbol(a[0]) && respond_to(a[0], intern("to_str"), true) {
        let s = expect_str(th, a[0])?;
        crate::string::str_to_sym(th, s)?;
    }
    let new = expect_sym(th, a[0])?;
    let old = expect_sym(th, a[1])?;
    modify_check(th, s)?;
    alias_method(th, s, new, old)?;
    Ok(new)
}
fn m_remove_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for &n in a {
        let n = expect_sym(th, n)?;
        modify_check(th, s)?;
        if cdata(s).mtable.remove(&n.0).is_none() {
            return Err(raise_name_error(th, format!("method '{}' not defined in {}", sym_str(n), class_name(s)), n, s));
        }
        vm().method_serial += 1;
        jdruby_runtime::assume::method_changed(n);
        removal_hook(th, s, n, "removed")?;
    }
    Ok(s)
}
/// compat11: method_removed / method_undefined (singleton_method_* on the attached object);
/// the built-in no-op defaults are skipped.
fn removal_hook(th: &mut Thread, s: Value, n: Value, kind: &str) -> R<()> {
    let d = cdata(s);
    let (recv, hook) = if d.singleton { (d.attached, intern(&format!("singleton_method_{}", kind))) } else { (s, intern(&format!("method_{}", kind))) };
    if let Some(m) = find_method(class_of(recv), hook) {
        if rme(m).kind != MeKind::Builtin {
            call(th, recv, hook, &[n])?;
        }
    }
    Ok(())
}
fn m_undef_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for &n in a {
        let n = expect_sym(th, n)?;
        modify_check(th, s)?;
        if find_method(s, n).is_none() {
            // rb_print_undef: a singleton class of a class/module is named after it
            let shown = if cdata(s).singleton && is_class_or_module(cdata(s).attached) { cdata(s).attached } else { s };
            return Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(n), kind_word(shown), class_name(shown)), n, s));
        }
        undef_method(s, n);
        removal_hook(th, s, n, "undefined")?;
    }
    Ok(s)
}
fn attr_names(th: &mut Thread, a: &[Value]) -> R<Vec<Value>> {
    let mut out = Vec::new();
    for &n in a {
        let n = expect_sym(th, n)?;
        let b = sym_bytes(n);
        let ok = !b.is_empty() && (b[0].is_ascii_alphabetic() || b[0] == b'_' || b[0] >= 0x80) && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80);
        if !ok {
            return Err(raise_name_error(th, format!("invalid attribute name '{}'", sym_str(n)), n, Value::NIL));
        }
        out.push(n);
    }
    Ok(out)
}
fn def_attr(th: &mut Thread, s: Value, a: &[Value], r: bool, w: bool) -> R {
    let cref = cref_of(caller_frame(th));
    let visi = if rcref(cref).klass == s { rcref(cref).visi } else { Visi::Public };
    let mut defined = Vec::new();
    for n in attr_names(th, a)? {
        let iv = intern(&format!("@{}", sym_str(n)));
        if r {
            let me = me_new(s, n, MeKind::AttrReader, visi);
            rme(me).extra = iv;
            wb(me, iv);
            rme(me).arity = 0;
            add_method(s, n, me);
            defined.push(n);
        }
        if w {
            let wn = intern(&format!("{}=", sym_str(n)));
            let me = me_new(s, wn, MeKind::AttrWriter, visi);
            rme(me).extra = iv;
            wb(me, iv);
            rme(me).arity = 1;
            add_method(s, wn, me);
            defined.push(wn);
        }
    }
    for &n in defined.iter() {
        method_added_hook(th, s, n)?;
    }
    Ok(ary_new(defined))
}
fn set_visi(th: &mut Thread, s: Value, a: &[Value], v: Visi) -> R {
    if a.is_empty() {
        let c = visibility_cref(caller_frame(th));
        if rcref(c).klass == s {
            rcref(c).visi = v;
            rcref(c).module_func = false;
        }
        return Ok(Value::NIL);
    }
    modify_check(th, s)?;
    for &n in a {
        let names = if is_array(n) { ary(n).clone() } else { vec![n] };
        for n in names {
            let n = expect_sym(th, n)?;
            // CRuby rb_export_method: a module also finds the method in Object
            if cdata(s).is_module && find_method(s, n).is_none() {
                if let Some(me) = find_method(vm().c.object, n).filter(|&m| rme(m).kind != MeKind::Undef) {
                    let m = me_dup(me);
                    rme(m).visi = v;
                    add_method(s, n, m);
                    continue;
                }
            }
            set_visibility(th, s, n, v)?;
        }
    }
    Ok(if a.len() == 1 { a[0] } else { ary_new(a.to_vec()) })
}
fn m_module_function(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_class(s) {
        return Err(th.type_error("module_function must be called for modules"));
    }
    if a.is_empty() {
        let c = visibility_cref(caller_frame(th));
        if rcref(c).klass == s {
            rcref(c).module_func = true;
            rcref(c).visi = Visi::Private;
        }
        return Ok(Value::NIL);
    }
    let sc = singleton_class(th, s)?;
    for &n in a {
        let n = expect_sym(th, n)?;
        // rb_mod_modfunc: a module also finds Object's (Kernel's) methods
        let lookup = |c| find_method(c, n).and_then(|me| method_body(c, me));
        let own = lookup(s);
        let me = match own.or_else(|| lookup(vm().c.object)) {
            Some(m) => m,
            None => return Err(raise_name_error(th, format!("undefined method '{}' for module '{}'", sym_str(n), class_name(s)), n, s)),
        };
        if own.is_none() {
            // found in Object: the module gets its own private copy (rb_export_method)
            let mp = me_dup(me);
            rme(mp).visi = Visi::Private;
            rme(mp).owner = s;
            add_method(s, n, mp);
        }
        let m2 = me_dup(me);
        rme(m2).visi = Visi::Public;
        // the copy belongs to the singleton class (as entry.rs define_compiled does):
        // rspec-mocks only stashes/restores methods owned by the singleton class
        rme(m2).owner = sc;
        add_method(sc, n, m2);
        // compat12: the singleton copy fires singleton_method_added (rb_mod_modfunc)
        jdruby_runtime::entry::method_added_hook(th, sc, n)?;
        set_visibility(th, s, n, Visi::Private)?;
    }
    Ok(if a.len() == 1 { a[0] } else { ary_new(a.to_vec()) })
}
fn class_visi(th: &mut Thread, s: Value, a: &[Value], v: Visi) -> R {
    let sc = singleton_class(th, s)?;
    for &n in a {
        let names = if is_array(n) { ary(n).clone() } else { vec![n] };
        for n in names {
            let n = expect_sym(th, n)?;
            set_visibility(th, sc, n, v)?;
        }
    }
    Ok(Value::NIL)
}
fn valid_const_name(b: &[u8]) -> bool {
    // a non-ASCII first character must be an uppercase letter (rb_sym_constant_char_p)
    let first_ok = |b: &[u8]| b[0].is_ascii_uppercase() || b[0] >= 0x80 && std::str::from_utf8(b).ok().and_then(|s| s.chars().next()).is_none_or(|c| c.is_uppercase() || c.to_lowercase().next() != Some(c));
    !b.is_empty() && first_ok(b) && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80)
}
// Constant names are not necessarily UTF-8. Split paths without replacing
// bytes in other encodings (e.g. EUC-JP) before the symbol table lookup.
fn const_parts(mut name: &[u8]) -> Vec<&[u8]> {
    let mut parts = vec![];
    while let Some(pos) = name.windows(2).position(|p| p == b"::") {
        parts.push(&name[..pos]);
        name = &name[pos + 2..];
    }
    parts.push(name);
    parts
}
fn m_const_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let name = expect_sym(th, a[0])?;
    let n = sym_bytes(name);
    let inherit = a.len() < 2 || a[1].truthy();
    let mut cur = s;
    let parts = const_parts(n);
    if parts.last().is_none_or(|p| p.is_empty()) || is_symbol(a[0]) && parts.len() > 1 {
        return Err(raise_name_error(th, format!("wrong constant name {}", String::from_utf8_lossy(n)), a[0], s));
    }
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() && i == 0 {
            cur = vm().c.object;
            continue;
        }
        if !valid_const_name(p) {
            return Err(raise_name_error(th, format!("wrong constant name {}", String::from_utf8_lossy(p)), intern_bytes(p), s));
        }
        let sym = if parts.len() == 1 { name } else { intern_bytes_enc(p, sym_enc(name).unwrap_or(ENC_UTF8)) };
        if !is_class_or_module(cur) {
            let ins = inspect_str(th, cur)?;
            return Err(th.type_error(format!("{} does not refer to class/module", ins)));
        }
        // CRuby rb_mod_const_get: segments after the first are looked up with rb_const_get_from (no Object fallback)
        let later = i > 0 && !(i == 1 && parts[0].is_empty());
        let base = cur;
        cur = if inherit { const_get_in(th, cur, sym, later)? } else {
            // pending autoload counts (Zeitwerk eager_load: const_get(cname, false))
            jdruby_runtime::entry::const_warn_if_deprecated(th, cur, sym)?;
            match const_get_own(cur, sym) {
                Some(v) => v,
                None => match jdruby_runtime::entry::autoload_load(th, cur, sym)? {
                    Some(v) => v,
                    None => return Err(raise_uninit_const(th, cur, sym)),
                },
            }
        };
        // Dynamic lookups observe the same Ractor boundary as A::B, even
        // with inheritance disabled or a multi-segment string path.
        if ractor_seen() { ractor_iso_check(th, 1, base, sym, cur)?; }
    }
    Ok(cur)
}
fn m_const_set(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    if !valid_const_name(sym_bytes(n)) {
        return Err(raise_name_error(th, format!("wrong constant name {}", sym_str(n)), n, s));
    }
    check_frozen(th, s)?;
    // cg29: CRuby warns "already initialized constant" here too (records the site)
    jdruby_runtime::entry::const_redefine_warn(th, s, n)?;
    const_set(s, n, a[1]);
    const_added_hook(th, s, n)?;
    Ok(a[1])
}
/// Module#const_source_location(name, inherit = true) (CRuby rb_mod_const_source_location).
fn m_const_source_location(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let inherit = a.len() < 2 || a[1].truthy();
    let sym_given = is_symbol(a[0]);
    let name = if sym_given {
        a[0]
    } else {
        let text = expect_str(th, a[0])?;
        intern_bytes_enc(&rstr(text).s, str_enc(text))
    };
    let n = sym_bytes(name);
    let wrong = |th: &mut Thread, p: &[u8]| raise_name_error(th, format!("wrong constant name {}", String::from_utf8_lossy(p)), intern_bytes(p), s);
    let parts = const_parts(n);
    if sym_given && parts.len() > 1 {
        return Err(wrong(th, &n));
    }
    let mut cur = s;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() && i == 0 && parts.len() > 1 {
            cur = vm().c.object;
            continue;
        }
        if !valid_const_name(p) {
            return Err(wrong(th, if p.is_empty() { n } else { p }));
        }
        let sym = if parts.len() == 1 { name } else { intern_bytes_enc(p, sym_enc(name).unwrap_or(ENC_UTF8)) };
        if i + 1 < parts.len() {
            cur = if inherit { const_get_in(th, cur, sym, i > 0)? } else {
                match const_get_own(cur, sym) {
                    Some(v) => v,
                    None => return Err(raise_uninit_const(th, cur, sym)),
                }
            };
            if !is_class_or_module(cur) {
                let ins = inspect_str(th, cur)?;
                return Err(th.type_error(format!("{} does not refer to class/module", ins)));
            }
            continue;
        }
        let mut chain = if inherit { ancestors(cur).to_vec() } else { vec![cur] };
        if inherit && cdata(cur).is_module && !chain.contains(&vm().c.object) {
            chain.push(vm().c.object);
        }
        for k in chain {
            let has = const_get_own(k, sym).is_some() || cdata(k).autoload.contains_key(&sym.0);
            if has {
                let site = match autoload_declaration_elsewhere(k, sym) {
                    Some(reg) => reg.site,
                    None => jdruby_runtime::entry::const_site(k, sym),
                };
                return Ok(match site {
                    Some((f, l)) => ary_new(vec![str_from(&f), Value::fixnum(l as i64)]),
                    None => ary_new(vec![]),
                });
            }
        }
        return Ok(Value::NIL);
    }
    Ok(Value::NIL)
}
fn m_const_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let name = expect_sym(th, a[0])?;
    let n = sym_bytes(name);
    let inherit = a.len() < 2 || a[1].truthy();
    let mut cur = s;
    let parts = const_parts(n);
    if is_symbol(a[0]) && parts.len() > 1 || n.is_empty() {
        return Err(raise_name_error(th, format!("wrong constant name {}", String::from_utf8_lossy(n)), name, s));
    }
    for (i, p) in parts.iter().copied().enumerate() {
        if p.is_empty() && i == 0 && parts.len() > 1 {
            cur = vm().c.object;
            continue;
        }
        if !valid_const_name(p) {
            return Err(raise_name_error(th, format!("wrong constant name {}", String::from_utf8_lossy(if p.is_empty() { n } else { p })), intern_bytes(p), s));
        }
        if !is_class_or_module(cur) {
            return Ok(Value::FALSE);
        }
        let sym = if parts.len() == 1 { name } else { intern_bytes_enc(p, sym_enc(name).unwrap_or(ENC_UTF8)) };
        // a registered autoload counts as defined unless it is running now or its feature
        // is already provided / being required without defining the constant (CRuby)
        // (other threads see an autoload running in one thread as still defined)
        let pending = |k: Value| cdata(k).autoload.get(&sym.0).is_some_and(|path| autoload_in_progress_elsewhere(k, sym) || !autoload_in_progress(k, sym) && !resolve_feature(path).is_some_and(|f| feature_provided(&f)));
        let v = if inherit {
            const_lookup(cur, sym).or_else(|| {
                let mut chain: Vec<Value> = ancestors(cur).to_vec();
                if cdata(cur).is_module || cdata(cur).singleton {
                    chain.extend(ancestors(vm().c.object).iter().copied());
                }
                chain.into_iter().any(|k| pending(k)).then_some(Value::TRUE)
            })
        } else {
            const_get_own(cur, sym).or_else(|| pending(cur).then_some(Value::TRUE))
        };
        match v {
            Some(v) => cur = v,
            None => return Ok(Value::FALSE),
        }
    }
    Ok(Value::TRUE)
}
fn m_constants(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let inherit = a.is_empty() || a[0].truthy();
    let mut out: Vec<Value> = Vec::new();
    let list: Vec<Value> = if inherit { ancestors(s).to_vec() } else { vec![s] };
    for m in list {
        if inherit && m == vm().c.object && s != m {
            break;
        }
        for &k in cdata(m).const_order.iter() {
            if (cdata(m).consts.contains_key(&k) || cdata(m).autoload.contains_key(&k)) && !cdata(m).private_consts.contains(&k) && !out.contains(&Value(k)) {
                out.push(Value(k));
            }
        }
        // registered autoloads count as constants (also while one is running)
        let mut al: Vec<u64> = cdata(m).autoload.keys().copied().filter(|k| !cdata(m).private_consts.contains(k) && !out.contains(&Value(*k))).collect();
        al.sort_unstable();
        out.extend(al.into_iter().map(Value));
    }
    // internal names (lowercase first letter: "fatal"-like hidden constants) are not listed
    out.retain(|&k| !sym_bytes(k).first().is_some_and(|c| c.is_ascii_lowercase() || *c == b'_'));
    Ok(ary_new(out))
}
/// Module.constants: with an argument Module#constants on Module; without, the constants
/// visible at the call site (CRuby rb_mod_s_constants: each lexical scope's constants,
/// then Object's with its ancestors) (compat7: core/module/constants_spec).
fn m_s_constants(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !a.is_empty() || s != vm().c.module {
        return m_constants(th, s, a, b);
    }
    let mut out: Vec<Value> = Vec::new();
    let mut c = cref_of(caller_frame(th));
    while c.is_heap() && !rcref(c).parent.is_nil() {
        let k = rcref(c).klass;
        let l = m_constants(th, k, &[Value::FALSE], Value::NIL)?;
        for &x in ary_ref(l).iter() {
            if !out.contains(&x) {
                out.push(x);
            }
        }
        c = rcref(c).parent;
    }
    let l = m_constants(th, vm().c.object, &[Value::TRUE], Value::NIL)?;
    for &x in ary_ref(l).iter() {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    Ok(ary_new(out))
}
fn m_nesting(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let mut c = cref_of(caller_frame(th));
    let out = ary_new(vec![]);
    while c.is_heap() && !rcref(c).parent.is_nil() {
        let k = rcref(c).klass;
        if ary_ref(out).last() != Some(&k) {
            ary_push(out, k);
        }
        c = rcref(c).parent;
    }
    Ok(out)
}
fn m_const_missing(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // compat12: a String name is converted first (rb_to_id)
    let n0 = if is_string(a[0]) { crate::string::str_to_sym(th, a[0])? } else { a[0] };
    let a = &[n0][..];
    // CRuby: the receiver's #name, or #inspect when that is nil (user overrides count)
    if s != vm().c.object && is_class_or_module(s) && a[0].is_static_sym() {
        let n = call_str(th, s, "name", &[])?;
        let shown = if is_string(n) { str_lossy(n) } else { let i = call_str(th, s, "inspect", &[])?; if is_string(i) { str_lossy(i) } else { class_name(s) } };
        return Err(raise_name_error(th, format!("uninitialized constant {}::{}", shown, sym_str(a[0])), a[0], s));
    }
    Err(raise_uninit_const(th, s, a[0]))
}
fn m_remove_const(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    check_frozen(th, s)?;
    jdruby_runtime::entry::const_warn_if_deprecated(th, s, n)?;
    check_frozen(th, s)?;
    // removing a constant that is only an autoload drops the autoload (returns nil)
    if cdata(s).autoload.remove(&n.0).is_some() && !cdata(s).consts.contains_key(&n.0) {
        cdata(s).forget_constant(n);
        vm().const_serial += 1;
        return Ok(Value::NIL);
    }
    match cdata(s).consts.remove(&n.0) {
        Some(v) => {
            cdata(s).forget_constant(n);
            cdata(s).const_order.retain(|&k| k != n.0);
            vm().const_serial += 1;
            Ok(v)
        }
        None => Err(raise_name_error(th, format!("constant {}::{} not defined", class_name(s), sym_str(n)), n, s)),
    }
}
fn m_deprecate_constant(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_frozen(th, s)?;
    for &n in a {
        let n = expect_sym(th, n)?;
        check_frozen(th, s)?;
        if const_get_own(s, n).is_none() && !cdata(s).autoload.contains_key(&n.0) {
            let msg = if s == vm().c.object { format!("constant {} not defined", sym_str(n)) } else { format!("constant {}::{} not defined", class_name(s), sym_str(n)) };
            return Err(raise_name_error(th, msg, n, s));
        }
        jdruby_runtime::entry::deprecate_const(s, n);
    }
    Ok(s)
}
fn m_private_constant(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    set_const_visibility(th, s, a, true)
}
fn m_public_constant(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    set_const_visibility(th, s, a, false)
}
/// CRuby set_const_visibility: every name must be a constant (or autoload) of `s` itself.
fn set_const_visibility(th: &mut Thread, s: Value, a: &[Value], private: bool) -> R {
    check_frozen(th, s)?;
    for &n in a {
        let n = expect_sym(th, n)?;
        check_frozen(th, s)?;
        if const_get_own(s, n).is_none() && !cdata(s).autoload.contains_key(&n.0) {
            let msg = if s == vm().c.object { format!("constant {} not defined", sym_str(n)) } else { format!("constant {}::{} not defined", class_name(s), sym_str(n)) };
            return Err(raise_name_error(th, msg, n, s));
        }
        if private {
            cdata(s).private_consts.insert(n.0);
        } else {
            cdata(s).private_consts.remove(&n.0);
        }
        vm().const_serial += 1;
    }
    Ok(Value::NIL)
}
fn cvar_name(th: &mut Thread, recv: Value, v: Value) -> R {
    let n = expect_sym(th, v)?;
    if !sym_bytes(n).starts_with(b"@@") {
        return Err(raise_name_error(th, format!("'{}' is not allowed as a class variable name", sym_str(n)), v, recv));
    }
    Ok(n)
}
fn m_cvar_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = cvar_name(th, s, a[0])?;
    match cvar_lookup_checked(th, s, n)? {
        Some((_, v)) => Ok(v),
        None => Err(raise_name_error(th, format!("uninitialized class variable {} in {}", sym_str(n), class_name(s)), n, s)),
    }
}
fn m_cvar_set(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = cvar_name(th, s, a[0])?;
    check_frozen(th, s)?;
    cvar_set(s, n, a[1]);
    Ok(a[1])
}
fn m_remove_cvar(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = cvar_name(th, s, a[0])?;
    check_frozen(th, s)?;
    if let Some(v) = cdata(s).cvars.remove(&n.0) {
        return Ok(v);
    }
    if cvar_lookup(s, n).is_some() {
        return Err(raise_name_error(th, format!("cannot remove {} for {}", sym_str(n), class_name(s)), n, s));
    }
    Err(raise_name_error(th, format!("class variable {} not defined for {}", sym_str(n), class_name(s)), n, s))
}
fn m_cvar_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = cvar_name(th, s, a[0])?;
    Ok(bool_v(cvar_lookup(s, n).is_some()))
}
fn m_cvars(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut out = Vec::new();
    // compat11: class_variables(false) lists only the receiver's own
    let inherit = a.first().is_none_or(|v| v.truthy());
    for &m in ancestors(s) {
        if !inherit && m != s {
            break;
        }
        for &k in cdata(m).cvars.keys() {
            if !out.contains(&Value(k)) {
                out.push(Value(k));
            }
        }
    }
    Ok(ary_new(out))
}
fn m_class_eval(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !b.is_nil() && !a.is_empty() {
        return Err(raise_argc(th, a.len(), 0, 0)); // compat11: block and arguments
    }
    if b.is_nil() {
        if !a.is_empty() {
            check_args(th, a, 1, 3)?;
            let bnd = crate::kernel::caller_binding_as(th, s)?;
            let _g = root_scope();
            root(bnd);
            return crate::kernel::eval_string(th, a[0], s, Some(s), bnd, argo(a, 1), argo(a, 2));
        }
        return Err(raise_argc(th, 0, 1, 3));
    }
    let p = crate::kernel::proc_with_cref(b, s, s);
    call_proc_full(th, p, s, &[s], Value::NIL, false, Value::NIL)
}
fn m_class_exec(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    if b.is_nil() {
        return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
    }
    let p = crate::kernel::proc_with_cref(b, s, s);
    call_proc_full(th, p, s, a, Value::NIL, kw, Value::NIL)
}
fn m_freeze(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(freeze(s))
}
fn m_module_new(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let m = module_new();
    if s != vm().c.module && is_class(s) {
        // `class GM < Module; end; GM.new`: an instance of the subclass, set up by its
        // #initialize (Module#initialize runs the block)
        hdr(m).class = s;
        wb(m, s);
        let kw = th.take_kw();
        call_kw(th, m, sym::INITIALIZE, a, b, kw)?;
        return Ok(m);
    }
    if b.truthy() {
        m_class_eval(th, m, &[], b)?;
    }
    Ok(m)
}
pub(crate) fn m_autoload(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    if !valid_const_name(sym_bytes(n)) {
        return Err(raise_name_error(th, format!("autoload must be constant name: {}", sym_str(n)), n, s));
    }
    let pv = if is_string(a[1]) { a[1] } else if call_str(th, a[1], "respond_to?", &[intern("to_path")])?.truthy() { call_str(th, a[1], "to_path", &[])? } else { a[1] };
    let p = expect_string(th, pv)?;
    if p.is_empty() {
        return Err(th.arg_error("empty file name"));
    }
    // an already defined constant wins over a later autoload (CRuby)
    if const_get_own(s, n).is_some() {
        return Ok(Value::NIL);
    }
    check_frozen(th, s)?;
    cdata(s).autoload.insert(n.0, p);
    // a constant cached further up the lookup chain must not be served any more
    vm().const_serial += 1;
    jdruby_runtime::entry::const_site_record(th, s, n);
    const_added_hook(th, s, n)?;
    Ok(Value::NIL)
}
/// Module#autoload?(name, inherit = true): the registered path while the constant is
/// still unloaded, else nil.
pub fn m_autoload_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() || a.len() > 2 {
        return Err(raise_argc(th, a.len(), 1, 2));
    }
    let n = expect_sym(th, a[0])?;
    let inherit = a.get(1).map_or(true, |v| v.truthy());
    let chain = if inherit { ary(call_str(th, s, "ancestors", &[])?).clone() } else { vec![s] };
    for c in chain {
        if let Some(reg) = autoload_declaration_elsewhere(c, n) {
            return Ok(str_from(reg.path));
        }
        if let Some(p) = cdata(c).autoload.get(&n.0) {
            // nil once the constant exists or the feature is provided / being required
            if const_get_own(c, n).is_some() || resolve_feature(p).is_some_and(|f| feature_provided(&f)) {
                return Ok(Value::NIL);
            }
            return Ok(str_from(p.clone()));
        }
        if const_get_own(c, n).is_some() {
            return Ok(Value::NIL);
        }
    }
    Ok(Value::NIL)
}
fn m_instance_variable_names(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_collect(ivar_list(s).into_iter().map(|(k, _)| str_from(sym_str(k)))))
}

// ---- Class ------------------------------------------------------------------------
fn c_new(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    new_instance(th, s, a, b, kw)
}
/// compat12: the allocator of an uninitialized class (Class.allocate)
fn uninit_alloc(th: &mut Thread, _c: Value) -> R {
    Err(th.type_error("can't instantiate uninitialized class"))
}
fn c_allocate(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // Class.allocate: a class object that is not initialized yet (CRuby rb_class_s_alloc)
    if s == vm().c.class {
        let k = class_new(vm().c.object);
        cdata(k).alloc = Some(uninit_alloc);
        return Ok(k);
    }
    alloc_instance(th, s)
}
fn c_superclass(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if cdata(s).alloc == Some(uninit_alloc as AllocFn) {
        return Err(th.type_error("uninitialized class"));
    }
    let sup = cdata(s).superclass;
    if cdata(s).singleton {
        return Ok(sup);
    }
    Ok(superclass_of(s))
}
fn c_subclasses(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(cdata(s).subclasses.iter().rev().copied().filter(|&c| !cdata(c).singleton).collect()))
}
fn c_class_new(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    let sup = if a.is_empty() { vm().c.object } else { a[0] };
    if !is_class(sup) {
        return Err(th.type_error(format!("superclass must be an instance of Class (given an instance of {})", class_name(obj_class(sup)))));
    }
    if cdata(sup).singleton {
        return Err(th.type_error("can't make subclass of singleton class"));
    }
    if sup == vm().c.class {
        return Err(th.type_error("can't make subclass of Class"));
    }
    let c = class_new(sup);
    call(th, sup, sym::INHERITED, &[c])?;
    if b.truthy() {
        m_class_eval(th, c, &[], b)?;
    }
    Ok(c)
}
fn c_attached(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if !cdata(s).singleton {
        let n = class_name(s);
        return Err(th.type_error(format!("'{}' is not a singleton class", n)));
    }
    Ok(cdata(s).attached)
}

pub fn init() {
    let c = &vm().c;
    let (m, cl) = (c.module, c.class);
    // CRuby Init_class_hierarchy: BasicObject is a constant of itself too (a BasicObject
    // subclass body can name BasicObject; BasicObject.constants includes it)
    const_set(c.basic_object, intern("BasicObject"), c.basic_object);
    def(m, "name", 0, m_name);
    def(m, "set_temporary_name", 1, m_set_temporary_name);
    def(m, "to_s", 0, m_to_s);
    def(m, "inspect", 0, m_to_s);
    def(m, "===", 1, m_eqq);
    def(m, "==", 1, |_, s, a, _| Ok(bool_v(s == a[0])));
    def(m, "<", 1, m_lt);
    def(m, "<=", 1, m_le);
    def(m, ">", 1, m_gt);
    def(m, ">=", 1, m_ge);
    def(m, "<=>", 1, m_cmp);
    def(m, "ancestors", 0, m_ancestors);
    def(m, "include", -1, m_include);
    def(m, "prepend", -1, m_prepend);
    def_private(m, "append_features", 1, m_append_features);
    def_private(m, "prepend_features", 1, m_prepend_features);
    def_private(m, "extend_object", 1, m_extend_object);
    def(m, "include?", 1, m_include_p);
    def(m, "included_modules", 0, m_included_modules);
    def(m, "instance_methods", -1, m_instance_methods);
    def(m, "public_instance_methods", -1, m_public_instance_methods);
    def(m, "private_instance_methods", -1, m_private_instance_methods);
    def(m, "undefined_instance_methods", 0, m_undefined_instance_methods);
    def(m, "protected_instance_methods", -1, m_protected_instance_methods);
    def(m, "method_defined?", -1, m_method_defined);
    def(m, "public_method_defined?", -1, m_public_method_defined);
    def(m, "private_method_defined?", -1, m_private_method_defined);
    def(m, "protected_method_defined?", -1, m_protected_method_defined);
    def(m, "instance_method", 1, m_instance_method);
    def(m, "public_instance_method", 1, m_public_instance_method);
    def(m, "define_method", -1, m_define_method);
    def(m, "alias_method", 2, m_alias_method);
    def(m, "remove_method", -1, m_remove_method);
    def(m, "undef_method", -1, m_undef_method);
    def(m, "attr_reader", -1, |th, s, a, _| def_attr(th, s, a, true, false));
    def(m, "attr", -1, |th, s, a, _| {
        // legacy attr(name, true/false): reader (+ writer when true), with a warning
        if a.len() == 2 && (a[1] == Value::TRUE || a[1] == Value::FALSE) {
            if gvar_raw("$VERBOSE").truthy() {
                let site = backtrace(th, 0).first().map(|l| l.split(":in ").next().unwrap_or(l).to_string());
                let pre = site.map(|s| format!("{}: ", s)).unwrap_or_default();
                call(th, vm().c.warning, intern("warn"), &[str_from(format!("{pre}warning: optional boolean argument is obsoleted\n"))])?;
            }
            return def_attr(th, s, &a[..1], true, a[1] == Value::TRUE);
        }
        def_attr(th, s, a, true, false)
    });
    def(m, "attr_writer", -1, |th, s, a, _| def_attr(th, s, a, false, true));
    def(m, "attr_accessor", -1, |th, s, a, _| def_attr(th, s, a, true, true));
    // private in CRuby (rb_define_private_method)
    def_private(m, "public", -1, |th, s, a, _| set_visi(th, s, a, Visi::Public));
    def_private(m, "private", -1, |th, s, a, _| set_visi(th, s, a, Visi::Private));
    def_private(m, "protected", -1, |th, s, a, _| set_visi(th, s, a, Visi::Protected));
    def_private(m, "module_function", -1, m_module_function);
    // keyword flagging of *args is not modelled: kwargs already pass through splats
    def_private(m, "ruby2_keywords", -1, |_, _, _, _| Ok(Value::NIL));
    // deprecation warnings for constants are not emitted (CRuby: only with -W:deprecated)
    def(m, "deprecate_constant", -1, m_deprecate_constant);
    def(m, "private_class_method", -1, |th, s, a, _| class_visi(th, s, a, Visi::Private));
    def(m, "public_class_method", -1, |th, s, a, _| class_visi(th, s, a, Visi::Public));
    def(m, "private_constant", -1, m_private_constant);
    def(m, "public_constant", -1, m_public_constant);
    def(m, "const_get", -1, m_const_get);
    def(m, "const_set", 2, m_const_set);
    def(m, "const_defined?", -1, m_const_defined);
    def(m, "constants", -1, m_constants);
    def_s(m, "constants", -1, m_s_constants);
    def(m, "const_missing", 1, m_const_missing);
    def_s(m, "nesting", 0, m_nesting);
    def(m, "const_source_location", -1, m_const_source_location);
    def_private(m, "remove_const", 1, m_remove_const);
    def(m, "class_variable_get", 1, m_cvar_get);
    def(m, "class_variable_set", 2, m_cvar_set);
    def(m, "remove_class_variable", 1, m_remove_cvar);
    def(m, "class_variable_defined?", 1, m_cvar_defined);
    def(m, "class_variables", -1, m_cvars);
    def(m, "class_eval", -1, m_class_eval);
    def(m, "module_eval", -1, m_class_eval);
    def(m, "class_exec", -1, m_class_exec);
    def(m, "module_exec", -1, m_class_exec);
    def(m, "freeze", 0, m_freeze);
    def(m, "autoload", 2, m_autoload);
    def(m, "autoload?", -1, m_autoload_p);
    def(m, "hash", 0, identity_hash);
    def(m, "instance_variable_names", 0, m_instance_variable_names);
    // Lexical refinements: `refine` builds the Refinement module, `using` gives the
    // calling scope a new cref with the activated (target, refinement) pairs
    // (jdruby_runtime::cref_set_refs); dispatch consults them (call.rs site_refs).
    let refc = define_class("Refinement", vm().c.module);
    def(refc, "target", 0, |_, s, _, _| Ok(ivar_get(s, intern("__target"))));
    def(refc, "import_methods", -1, refinement_import_methods);
    def_private(refc, "include", -1, |th, _, _, _| Err(th.type_error("Refinement#include has been removed")));
    def_private(refc, "prepend", -1, |th, _, _, _| Err(th.type_error("Refinement#prepend has been removed")));
    for n in ["append_features", "prepend_features", "extend_object"] {
        undef_method(refc, intern(n));
    }
    def_private(m, "refine", 1, m_refine);
    def(m, "refinements", 0, |_, s, _, _| { let l = ivar_get(s, intern("__refinements")); Ok(if is_array(l) { ary_collect(ary_ref(l).clone().into_iter().map(|p| ary_ref(p)[1])) } else { ary_new(vec![]) }) });
    def_private(m, "using", 1, |th, s, a, _| { let fr = caller_frame(th); using_in(th, fr, a[0], false)?; Ok(s) });
    def_s(m, "used_modules", 0, |th, _, _, _| Ok(used_list(caller_frame(th), true)));
    def_s(m, "used_refinements", 0, |th, _, _, _| Ok(used_list(caller_frame(th), false)));
    for h in ["included", "extended", "prepended", "method_added", "method_removed", "method_undefined"] {
        def_private(m, h, 1, |_, _, _, _| Ok(Value::NIL));
    }
    def_s(m, "new", -1, m_module_new);
    def_private(m, "initialize", -1, |th, s, _, b| {
        if b.truthy() && !is_class(s) {
            m_class_eval(th, s, &[], b)?;
        }
        Ok(Value::NIL)
    });
    def(cl, "new", -1, c_new);
    jdruby_runtime::call::kwflat_builtin(c_new); // al2: flat keywords on to initialize
    def(cl, "allocate", 0, c_allocate);
    def(cl, "superclass", 0, c_superclass);
    def(cl, "subclasses", 0, c_subclasses);
    def(cl, "attached_object", 0, c_attached);
    def_private(cl, "inherited", 1, |_, _, _, _| Ok(Value::NIL));
    def_s(cl, "new", -1, c_class_new);
    // Class.new builds the class itself; #initialize only sees initialized classes
    def_private(cl, "initialize", -1, |th, s, a, _| {
        // compat12: an allocated class given Class itself (rb_check_inheritable)
        if cdata(s).alloc == Some(uninit_alloc as AllocFn) && a.first() == Some(&vm().c.class) {
            return Err(th.type_error("can't make subclass of Class"));
        }
        Err(th.type_error("already initialized class"))
    });
    undef_method(cl, intern("module_function"));
    undef_method(cl, intern("append_features"));
    undef_method(cl, intern("prepend_features"));
    undef_method(cl, intern("extend_object"));
}

/// Module.used_modules (`modules`) / Module.used_refinements of the scope of `fr`,
/// latest activation first.
fn used_list(fr: *mut Frame, modules: bool) -> Value {
    let refs = frame_refs(fr);
    let mut out: Vec<Value> = vec![];
    if is_array(refs) {
        let r = ary_ref(refs).to_vec();
        for i in (0..r.len() / 2).rev() {
            if r[2 * i] == Value::TRUE {
                continue;
            }
            let x = if modules { ivar_get(r[2 * i + 1], intern("__defined_at")) } else { r[2 * i + 1] };
            if x.is_heap() && !out.contains(&x) {
                out.push(x);
            }
        }
    }
    ary_new(out)
}
fn refinement_import_methods(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for &m in a {
        if !is_module(m) || is_class(m) {
            return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
        }
    }
    let own = |m: Value| {
        let mut v: Vec<(u64, Value)> = cdata(m).mtable.iter().map(|(k, v)| (*k, *v)).filter(|(_, me)| rme(*me).kind != MeKind::Undef).collect();
        v.sort_by_key(|x| x.0);
        v
    };
    let defined_at = ivar_get(s, intern("__defined_at"));
    for &m in a {
        for (k, me) in own(m) {
            if rme(me).kind == MeKind::Builtin {
                return Err(th.arg_error(format!("Can't import method which is not defined with Ruby code: {}#{}", class_name(m), sym_str(Value(k)))));
            }
        }
        if ancestors(m).len() > 1 {
            let ins = inspect_str(th, m)?;
            let msg = str_from(format!("warning: {} has ancestors, but Refinement#import_methods doesn't import their methods\n", ins));
            if !gvar_raw("$VERBOSE").is_nil() {
                call(th, vm().c.warning, intern("warn"), &[msg])?;
            }
        }
        // copies owned by the refinement; their scope activates the refinements of the
        // module defining the refinement (so imported methods see each other)
        for (k, me) in own(m) {
            let d = me_dup(me);
            rme(d).owner = s;
            wb(d, s);
            let base = if rme(me).cref.truthy() { rme(me).cref } else { top_cref() };
            let refs = if defined_at.is_heap() { vec![Value::TRUE, defined_at] } else { vec![] };
            let c = cref_with_refs(base, refs);
            rme(d).cref = c;
            wb(d, c);
            add_method(s, Value(k), d);
        }
    }
    Ok(s)
}
fn copy_cref(old: Value) -> Value {
    let o = rcref(old);
    let c = cref_new(o.klass, o.parent);
    let n = rcref(c);
    n.visi = o.visi;
    n.module_func = o.module_func;
    n.dynamic = o.dynamic;
    n.eval_block = o.eval_block;
    n.eval_receiver = o.eval_receiver;
    c
}
/// String eval inherits the caller's default method visibility. A change
/// belongs to this eval alone, even when a Binding supplies its locals.
pub(crate) fn visibility_cref(fr: *mut Frame) -> Value {
    let old = cref_of(fr);
    let Some(f) = (unsafe { fr.as_ref() }) else { return old };
    if f.meta.is_null() || unsafe { (*f.meta).kind } != FuncKind::Eval || !is_proc(f.data) {
        return old;
    }
    let c = copy_cref(old);
    rproc(f.data).cref = c;
    wb(f.data, c);
    let refs = cref_refs(old);
    if is_array(refs) && refs != cref_refs(rcref(c).parent) {
        cref_set_refs(c, refs);
    }
    c
}
/// A copy of `old` (same lexical class, parent and default visibility) whose active
/// refinements are `refs`.
fn cref_with_refs(old: Value, refs: Vec<Value>) -> Value {
    let c = copy_cref(old);
    let _g = root_scope();
    root(c);
    cref_set_refs(c, ary_new(refs));
    c
}
fn m_refine(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("no block given"));
    }
    if !is_class_or_module(a[0]) {
        return Err(th.type_error(format!("wrong argument type {} (expected Class or Module)", class_name(obj_class(a[0])))));
    }
    refinements_enable();
    let mut list = ivar_get(s, intern("__refinements"));
    if !is_array(list) {
        list = ary_new(vec![]);
        ivar_set_raw(s, intern("__refinements"), list);
    }
    let mut r = Value::NIL;
    for pair in ary_ref(list).clone() {
        if ary_ref(pair)[0] == a[0] {
            r = ary_ref(pair)[1];
        }
    }
    if r.is_nil() {
        r = module_new();
        hdr(r).class = const_get_own(vm().c.object, intern("Refinement")).unwrap_or(vm().c.module);
        ivar_set_raw(r, intern("__target"), a[0]);
        ivar_set_raw(r, intern("__defined_at"), s);
        ary_push(list, ary_new(vec![a[0], r]));
    }
    // the refine block sees every refinement of the enclosing module
    let p = crate::kernel::proc_with_cref(b, r, r);
    let pc = rproc(p).cref;
    let mut refs = vec![];
    let outer = cref_refs(rproc(b).cref);
    if is_array(outer) {
        refs.extend_from_slice(&ary_ref(outer).to_vec());
    }
    refs.push(Value::TRUE);
    refs.push(s);
    let c = cref_with_refs(pc, refs);
    rproc(p).cref = c;
    wb(p, c);
    call_proc_full(th, p, r, &[r], Value::NIL, false, Value::NIL)?;
    Ok(r)
}
/// `using m` in the scope of frame `fr` (`main`: main.using, else Module#using).
pub fn using_in(th: &mut Thread, fr: *mut Frame, m: Value, main: bool) -> R<()> {
    if !is_module(m) || is_class(m) {
        return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
    }
    if class_name(obj_class(m)) == "Refinement" {
        return Err(th.type_error("wrong argument type refinement"));
    }
    let bad = |th: &mut Thread| if main { th.runtime_error("main.using is permitted only at toplevel") } else { th.runtime_error("Module#using is not permitted in methods") };
    if fr.is_null() || unsafe { (*fr).meta.is_null() } {
        return Err(bad(th));
    }
    let kind = unsafe { (*(*fr).meta).kind };
    match kind {
        jdruby_abi::FuncKind::Method => return Err(bad(th)),
        jdruby_abi::FuncKind::Block | jdruby_abi::FuncKind::Lambda | jdruby_abi::FuncKind::ClassBody if main => return Err(bad(th)),
        _ => {}
    }
    let old = cref_of(fr);
    let mut refs = vec![];
    let cur = cref_refs(old);
    if is_array(cur) {
        refs.extend_from_slice(&ary_ref(cur).to_vec());
    }
    refinement_pairs(m, &mut refs);
    let c = cref_with_refs(old, refs);
    let f = unsafe { &mut *fr };
    let d = f.data;
    if is_proc(d) {
        rproc(d).cref = c;
        wb(d, c);
    } else {
        f.data = c;
    }
    Ok(())
}
fn find_const_in_ancestors(s: Value, n: Value) -> bool {
    ancestors(s).iter().any(|&m| const_get_own(m, n).is_some())
}
