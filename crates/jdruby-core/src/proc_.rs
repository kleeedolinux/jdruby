//! Proc, Method, UnboundMethod, Binding (minimal), Symbol.
use crate::util::*;
use jdruby_gc::Visitor;
use jdruby_runtime::*;

#[derive(Clone)]
pub struct MethodObj {
    pub recv: Value,
    pub me: Value,
    pub owner: Value,
    pub name: Value,
    pub bound: bool,
}
impl Payload for MethodObj {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.recv);
        v.visit_slot(&mut self.me);
        v.visit_slot(&mut self.owner);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl InlinePayload for MethodObj {
    const TAG: u8 = 5;
}
fn mo(v: Value) -> &'static mut MethodObj {
    typed::<MethodObj>(v).expect("method")
}
/// Capture both the definition used by `super` and the class that installed
/// the alias or changed its visibility. Neither changes on later redefinition.
fn capture_method(recv: Value, entry: Value, name: Value, bound: bool) -> Option<Value> {
    let start = if bound { class_of(recv) } else { recv };
    let me = method_body(start, entry)?;
    let mut owner = rme(entry).owner;
    if rme(entry).name != rme(entry).orig_name {
        if let Some(&c) = ancestors(start).iter().find(|&&c| cdata(c).mtable.get(&name.0) == Some(&entry)) {
            owner = c;
        }
    }
    let k = if bound { vm().c.method } else { vm().c.unbound_method };
    Some(inline_new(k, Kind::Method, MethodObj { recv, me, owner, name, bound }))
}
pub fn method_entry_of(v: Value) -> Option<Value> {
    typed::<MethodObj>(v).map(|m| m.me)
}
/// Method lookup that honours the refinements active where the running builtin was
/// called from (Kernel#method, #respond_to?, Module#instance_method).
pub fn find_method_at_caller(th: &Thread, cls: Value, name: Value) -> Option<Value> {
    if refinements_on() {
        let f = th.frame();
        if !f.is_null() {
            let refs = frame_refs(unsafe { (*f).prev });
            if is_array(refs) {
                return find_method_refined(cls, name, refs);
            }
        }
    }
    find_method(cls, name)
}
pub fn method_object(th: &mut Thread, recv: Value, name: Value, public_only: bool) -> R {
    let found = find_method_at_caller(th, class_of(recv), name).filter(|&me| !public_only || rme(me).visi == Visi::Public);
    match found.and_then(|entry| capture_method(recv, entry, name, true)) {
        Some(m) => Ok(m),
        _ => {
            if call(th, recv, sym::RESPOND_TO_MISSING, &[name, bool_v(!public_only)])?.truthy() {
                // (compat11: public_method asks respond_to_missing? with include_all = false)
                let me = me_new(class_of(recv), name, MeKind::Builtin, Visi::Public);
                // Distinguish missing methods using the same forwarding function.
                rme(me).extra = name;
                rme(me).rfn = Some(|th, s, a, b| {
                    let me = frame_me(th.frame());
                    let n = rme(me).name;
                    let mut v = vec![n];
                    v.extend_from_slice(a);
                    call_blk(th, s, sym::METHOD_MISSING, &v, b)
                });
                return Ok(inline_new(vm().c.method, Kind::Method, MethodObj { recv, me, owner: class_of(recv), name, bound: true }));
            }
            let desc = recv_desc(recv);
            let e = exc_new(vm().c.name_error, &format!("undefined method '{}' for {}", sym_str(name), desc));
            ivar_set_raw(e, sym::IV_NAME, name);
            ivar_set_raw(e, sym::IV_RECV, recv);
            Err(raise_value(th, e))
        }
    }
}
pub fn unbound_method_object(th: &mut Thread, cls: Value, name: Value) -> R {
    match find_method_at_caller(th, cls, name).and_then(|entry| capture_method(cls, entry, name, false)) {
        Some(m) => Ok(m),
        None => {
            let kind = if cdata(cls).is_module { "module" } else { "class" };
            Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(name), kind, class_name(cls)), name, cls))
        }
    }
}
fn params_list(meta: *const FuncMeta, lambda: bool) -> Value {
    let out = ary_new(vec![]);
    if meta.is_null() {
        ary_push(out, ary_new(vec![intern("rest")]));
        return out;
    }
    let m = unsafe { &*meta };
    let ps = &m.params;
    let pn = m.param_names;
    let mut k = 0usize;
    let mut next_name = |fallback_slot: Option<usize>| -> Option<Value> {
        let r = if !pn.is_null() {
            let v = Value(unsafe { *pn.add(k) });
            if v.is_nil() || v.0 == 0 || sym_bytes(v).is_empty() { None } else { Some(v) }
        } else {
            fallback_slot.filter(|&i| i < m.env_slots as usize && !m.env_names.is_null()).map(|i| Value(unsafe { *m.env_names.add(i) }))
        };
        k += 1;
        r
    };
    let req_kind = if lambda { "req" } else { "opt" };
    let mut slot = 0usize;
    let mut items: Vec<(&str, Option<Value>)> = Vec::new();
    for _ in 0..ps.req {
        items.push((req_kind, next_name(Some(slot))));
        slot += 1;
    }
    for _ in 0..ps.opt {
        items.push(("opt", next_name(Some(slot))));
        slot += 1;
    }
    if ps.rest_slot >= 0 {
        items.push(("rest", next_name(Some(ps.rest_slot as usize))));
        slot += 1;
    }
    for _ in 0..ps.post {
        items.push((req_kind, next_name(Some(slot))));
        slot += 1;
    }
    for i in 0..ps.kw_count as usize {
        let n = Value(unsafe { *ps.kw_names.add(i) });
        let _ = next_name(None);
        items.push((if i < ps.kw_required as usize { "keyreq" } else { "key" }, Some(n)));
    }
    if ps.kwrest_slot >= 0 {
        items.push(("keyrest", next_name(Some(ps.kwrest_slot as usize))));
    }
    if ps.flags & PARAM_NO_KWARGS != 0 {
        items.push(("nokey", None));
    }
    if ps.block_slot >= 0 {
        items.push(("block", next_name(Some(ps.block_slot as usize))));
    }
    let _ = slot;
    for (kind, name) in items {
        let mut v = vec![intern(kind)];
        if let Some(n) = name {
            v.push(n);
        }
        ary_push(out, ary_new(v));
    }
    out
}

// ---- Proc ------------------------------------------------------------------------
fn p_call(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    call_proc_kw(th, s, a, b, kw)
}
fn p_parameters(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    let (_, kw) = kwargs(th, a);
    let lambda = kw_get(th, kw, "lambda")?.filter(|v| !v.is_nil()).map_or(rproc(s).lambda, |v| v.truthy());
    let proc = rproc(s);
    if proc.meta.is_null() && proc.native.is_some() {
        if let Some(me) = method_entry_of(proc.extra) {
            if let Some(params) = crate::misc::gc_parameters(rme(me), lambda) {
                return Ok(params);
            }
        }
        // Symbol#to_proc has arity -2, with one required argument.
        if proc.arity == -2 {
            return Ok(ary_new(vec![ary_new(vec![intern("req")]), ary_new(vec![intern("rest")])]));
        }
    }
    Ok(params_list(proc.meta, lambda))
}
fn p_inspect(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let p = rproc(s);
    let loc = if p.meta.is_null() { String::new() } else { format!(" {}:{}", meta_file(p.meta), unsafe { (*p.meta).line }) };
    let sym = if p.native.is_some() && p.extra.is_static_sym() { format!("(&{})", sym_inspect(p.extra)) } else { String::new() };
    // CRuby builds it with rb_sprintf into a binary string
    let t = format!("#<Proc:{}{}{}{}>", addr_str(s), sym, loc, if p.lambda { " (lambda)" } else { "" });
    Ok(str_from_vec(t.into_bytes(), ENC_BINARY))
}
fn p_curry(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let ar = proc_arity(s);
    let n = if a.is_empty() { if ar < 0 { -ar - 1 } else { ar } } else { expect_int(th, a[0])? as i32 };
    if rproc(s).lambda && !a.is_empty() && ar >= 0 && n != ar {
        return Err(raise_argc(th, n as usize, ar as usize, ar as isize));
    }
    if rproc(s).lambda && !a.is_empty() && ar < 0 {
        // rb_proc_min_max_arity: min = required, max = required + optional (no rest)
        // a Method proc: the method's own parameters (compat12)
        let src = if rproc(s).native.is_some() && typed::<MethodObj>(rproc(s).extra).is_some() { rproc(s).extra } else { s };
        let ps = call_str(th, src, "parameters", &[])?;
        let (mut req, mut opt, mut rest) = (0usize, 0usize, false);
        for &p in ary_ref(ps).iter() {
            match sym_str(ary_ref(p)[0]) {
                "req" => req += 1,
                "opt" => opt += 1,
                "rest" => rest = true,
                _ => {}
            }
        }
        if (n as usize) < req || (!rest && n as usize > req + opt) || n < 0 {
            let max: isize = if rest { -1 } else { (req + opt) as isize };
            return Err(raise_argc(th, n.max(0) as usize, req, max));
        }
    }
    Ok(make_curry(s, n as usize, vec![]))
}
fn make_curry(p: Value, n: usize, got: Vec<Value>) -> Value {
    let st = ary_new(vec![p, Value::fixnum(n as i64), ary_new(got)]);
    native_proc(curry_call, st, -1, rproc(p).lambda)
}
fn curry_call(th: &mut Thread, me: Value, a: &[Value], _blk: Value) -> R {
    let st = rproc(me).extra;
    let (p, n) = (ary(st)[0], ary(st)[1].as_fixnum() as usize);
    let mut got = ary(ary(st)[2]).clone();
    got.extend_from_slice(a);
    if got.len() >= n {
        return call_proc(th, p, &got, Value::NIL);
    }
    Ok(make_curry(p, n, got))
}
fn p_compose(th: &mut Thread, s: Value, a: &[Value], right: bool) -> R {
    check_args(th, a, 1, 1)?;
    // CRuby proc_compose_to_{left,right}: the argument must respond to #call (no
    // #to_proc coercion); `self >> g` is a lambda iff self is, `self << g` iff g is
    // (a non-Proc callable counts as a lambda)
    if !is_proc(a[0]) && !respond_to(a[0], sym::CALL, true) {
        return Err(th.type_error("callable object is expected"));
    }
    let lambda = if right { !is_proc(s) || rproc(s).lambda } else { !is_proc(a[0]) || rproc(a[0]).lambda };
    let (f, g) = if right { (s, a[0]) } else { (a[0], s) };
    // (f >> g).call(x) == g.call(f.call(x))
    let st = ary_new(vec![f, g]);
    Ok(native_proc(
        |th, me, a, b| {
            let st = rproc(me).extra;
            let (f, g) = (ary(st)[0], ary(st)[1]);
            let x = call_kw(th, f, sym::CALL, a, b, false)?;
            call(th, g, sym::CALL, &[x])
        },
        st,
        -1,
        lambda,
    ))
}

// ---- Method ------------------------------------------------------------------------
fn same_def(x: Value, y: Value) -> bool {
    if x == y {
        return true;
    }
    let (a, b) = (rme(x), rme(y));
    a.owner == b.owner
        && a.kind == b.kind
        && a.func as usize == b.func as usize
        && a.rfn.map(|f| f as usize) == b.rfn.map(|f| f as usize)
        && a.meta() == b.meta()
        && a.extra == b.extra
}
fn method_eq(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = match typed::<MethodObj>(a[0]) {
        Some(o) => o,
        None => return Ok(Value::FALSE),
    };
    let m = mo(s);
    if obj_class(s) != obj_class(a[0]) || m.bound != o.bound || (m.bound && m.recv != o.recv) {
        return Ok(Value::FALSE);
    }
    Ok(bool_v(same_def(m.me, o.me)))
}
fn m_call(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    let m = mo(s);
    let (r, me) = (m.recv, m.me);
    invoke(th, r, me, a, b, kw)
}
fn check_bind(th: &mut Thread, method: Value, receiver: Value) -> R<()> {
    let owner = mo(method).owner;
    let owner = refinement_target(owner).unwrap_or(owner);
    if is_module(owner) || is_a(receiver, owner) {
        return Ok(());
    }
    if cdata(owner).singleton {
        return Err(th.type_error("singleton method called for a different object"));
    }
    Err(th.type_error(format!("bind argument must be an instance of {}", class_name(owner))))
}
fn m_super_method(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let o = mo(s);
    let start = if o.bound { class_of(o.recv) } else { o.recv };
    // A method bound to a receiver outside the module's hierarchy gets
    // a temporary ancestor for execution. Method#super_method follows the
    // recorded inclusion, which is absent in this case (proc.c).
    let owner = rme(o.me).owner;
    if o.bound && is_module(owner) && refinement_target(owner).is_none() && !ancestors(start).contains(&owner) {
        return Ok(Value::NIL);
    }
    let name = rme(o.me).orig_name;
    let next = find_super_method(start, o.me);
    Ok(next.and_then(|me| capture_method(o.recv, me, name, o.bound)).unwrap_or(Value::NIL))
}
fn m_to_proc(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let ar = me_arity(mo(s).me);
    Ok(native_proc(
        |th, p, a, b| {
            let m = rproc(p).extra;
            let kw = th.take_kw();
            let mm = mo(m);
            invoke(th, mm.recv, mm.me, a, b, kw)
        },
        s,
        ar,
        true,
    ))
}
fn m_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let m = mo(s);
    let owner = rme(m.me).owner;
    // compat12: an UnboundMethod of a singleton method shows the singleton class
    // ("#<Class:K>#z"), a Method its receiver ("K.z")
    let (sep, oname) = if cdata(owner).singleton {
        if m.bound { (".", inspect_str(th, cdata(owner).attached)?) } else { ("#", inspect_str(th, owner)?) }
    } else {
        ("#", class_name(owner))
    };
    // method_inspect: a receiver whose singleton class is attached to a class/module
    // is described by that singleton class (#<Class:String>)
    let recv_cls = if m.bound {
        let k = class_of(m.recv);
        if cdata(k).singleton && is_class_or_module(cdata(k).attached) { inspect_str(th, k)? } else { class_name(obj_class(m.recv)) }
    } else {
        class_name(m.recv)
    };
    let head = if m.bound && !cdata(owner).singleton && recv_cls != oname { format!("{}({})", recv_cls, oname) } else { oname };
    let kind = if m.bound { "Method" } else { "UnboundMethod" };
    let gc_params = crate::misc::gc_parameters(rme(m.me), true);
    let ps = gc_params.unwrap_or_else(|| params_list(rme(m.me).meta(), true));
    let mut parts = Vec::new();
    for p in ary(ps).clone() {
        let k = sym_str(ary(p)[0]);
        let n = ary(p).get(1).map(|x| sym_str(*x).to_string()).unwrap_or_default();
        parts.push(match k {
            "req" => if n.is_empty() { "_".into() } else { n },
            "opt" => format!("{}=...", if n.is_empty() { "_" } else { &n }),
            "rest" => format!("*{}", n),
            "keyreq" => format!("{}:", n),
            "key" => format!("{}: ...", n),
            "keyrest" => format!("**{}", n),
            "block" => format!("&{}", n),
            _ => n,
        });
    }
    if rme(m.me).kind == MeKind::Builtin && gc_params.is_none() {
        let ar = me_arity(m.me);
        parts = if ar >= 0 { (0..ar).map(|_| "_".to_string()).collect() } else { vec!["*".to_string()] };
    }
    let mm = rme(m.me).meta();
    let loc = if mm.is_null() { String::new() } else { format!(" {}:{}", meta_file(mm), unsafe { (*mm).line }) };
    let on = rme(m.me).orig_name;
    let name = if on.is_static_sym() && on != m.name { format!("{}({})", sym_str(m.name), sym_str(on)) } else { sym_str(m.name).to_string() };
    Ok(str_from(format!("#<{}: {}{}{}({}){}>", kind, head, sep, name, parts.join(", "), loc)))
}
fn m_parameters(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let me = mo(s).me;
    let m = rme(me);
    match m.kind {
        MeKind::Bmethod => Ok(params_list(rproc(m.extra).meta, true)),
        MeKind::AttrWriter => Ok(ary_new(vec![ary_new(vec![intern("req")])])),
        MeKind::AttrReader => Ok(ary_new(vec![])),
        MeKind::Builtin if !method_implemented(me) => Ok(ary_new(vec![])),
        MeKind::Builtin => {
            if let Some(params) = crate::misc::gc_parameters(m, true) {
                return Ok(params);
            }
            let out = ary_new(vec![]);
            // Kernel#warn is Ruby in CRuby (<internal:warning>): prism's polyfill/warn.rb
            // prepends anonymous modules unless its parameters show `category:`
            let kern = vm().c.kernel;
            if m.orig_name == intern("warn") && (m.owner == kern || cdata(m.owner).singleton && cdata(m.owner).attached == kern) {
                ary_push(out, ary_new(vec![intern("rest"), intern("msgs")]));
                ary_push(out, ary_new(vec![intern("key"), intern("uplevel")]));
                ary_push(out, ary_new(vec![intern("key"), intern("category")]));
                return Ok(out);
            }
            if m.arity >= 0 {
                for _ in 0..m.arity {
                    ary_push(out, ary_new(vec![intern("req")]));
                }
            } else {
                ary_push(out, ary_new(vec![intern("rest")]));
            }
            Ok(out)
        }
        _ => Ok(params_list(m.meta(), true)),
    }
}

// ---- Binding (runtime binding.rs payload: receiver, env chain, cref) -------------------------
pub use jdruby_runtime::Bind;
fn bpay(th: &mut Thread, s: Value) -> R<&'static mut Bind> {
    match binding_payload(s) {
        Some(b) => Ok(b),
        None => Err(th.type_error("wrong argument type (expected binding)")),
    }
}
fn lv_name(th: &mut Thread, v: Value) -> R<Value> {
    let n = if is_string(v) { intern(&str_lossy(v)) } else { expect_sym(th, v)? };
    let b = sym_bytes(n);
    let ok = !b.is_empty() && (b[0].is_ascii_lowercase() || b[0] == b'_' || b[0] >= 0x80) && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80);
    if !ok {
        return Err(raise_name_error(th, format!("wrong local variable name '{}' for {}", sym_str(n), "binding"), n, Value::NIL));
    }
    if numbered_param(b) {
        return Err(raise_name_error(th, format!("numbered parameter '{}' is not a local variable", sym_str(n)), n, Value::NIL));
    }
    Ok(n)
}
/// `_1` .. `_9`: block parameters, never binding locals.
fn numbered_param(b: &[u8]) -> bool {
    b.len() == 2 && b[0] == b'_' && (b'1'..=b'9').contains(&b[1])
}
fn b_lv_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = lv_name(th, a[0])?;
    bpay(th, s)?;
    match binding_local_get(s, n) {
        Some(v) => Ok(v),
        None => Err(raise_name_error(th, format!("local variable '{}' is not defined for {}", sym_str(n), any_to_s(s)), n, s)),
    }
}
fn b_lv_set(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = lv_name(th, a[0])?;
    bpay(th, s)?;
    binding_local_set(s, n, a[1]);
    Ok(a[1])
}
/// Implicit parameters of the binding's own (innermost) scope, as their binding slot
/// names: `it` is the slot "%it", numbered ones "_1".."_N" (lower.rs block params). compat5
fn implicit_slots(s: Value) -> Vec<String> {
    // yj7: a block without own locals binds its creator's Env (binding_of_frame):
    // its own scope is empty, the innermost Env belongs to an outer scope
    if let Some(p) = binding_payload(s) {
        if !p.meta.is_null() && unsafe { (*p.meta).env_slots } == 0 && matches!(unsafe { (*p.meta).kind }, jdruby_abi::FuncKind::Block | jdruby_abi::FuncKind::Lambda) {
            return vec![];
        }
    }
    let Some((_, _, scopes)) = binding_info(s) else { return vec![] };
    let Some(inner) = scopes.last() else { return vec![] };
    inner.iter().filter(|n| *n == "%it" || numbered_param(n.as_bytes())).cloned().collect()
}
/// Binding#implicit_parameter_get/defined? name: Symbol, String or #to_str;
/// returns the slot name, or NameError if `name` is no implicit parameter.
fn implicit_name(th: &mut Thread, v: Value) -> R<(String, Value)> {
    let n = if v.is_static_sym() || is_symbol(v) {
        sym_str(v).to_string()
    } else if is_string(v) {
        str_lossy(v)
    } else if respond_to(v, intern("to_str"), true) {
        let x = call_str(th, v, "to_str", &[])?;
        str_lossy(expect_str(th, x)?)
    } else {
        let i = inspect_str(th, v)?;
        return Err(th.type_error(format!("{} is not a symbol nor a string", i)));
    };
    if n == "it" {
        return Ok(("%it".into(), intern(&n)));
    }
    if numbered_param(n.as_bytes()) {
        let y = intern(&n);
        return Ok((n, y));
    }
    let y = intern(&n);
    Err(raise_name_error(th, format!("'{}' is not an implicit parameter", n), y, Value::NIL))
}
fn b_implicit_params(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    bpay(th, s)?;
    let mut v = implicit_slots(s);
    v.sort();
    Ok(ary_new(v.iter().map(|n| intern(if n == "%it" { "it" } else { n })).collect()))
}
fn b_implicit_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    bpay(th, s)?;
    let (slot, y) = implicit_name(th, a[0])?;
    if implicit_slots(s).contains(&slot) {
        if let Some(v) = binding_local_get(s, intern(&slot)) {
            return Ok(v);
        }
    }
    Err(raise_name_error(th, format!("implicit parameter '{}' is not defined for {}", sym_str(y), any_to_s(s)), y, s))
}
fn b_implicit_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    bpay(th, s)?;
    let (slot, _) = implicit_name(th, a[0])?;
    Ok(bool_v(implicit_slots(s).contains(&slot)))
}
fn b_locals(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    bpay(th, s)?;
    let names: Vec<Value> = binding_local_names(s).into_iter().filter(|&n| n.is_static_sym() && !numbered_param(sym_bytes(n)) && sym_bytes(n).first().is_some_and(|c| c.is_ascii_lowercase() || *c == b'_' || *c >= 0x80)).collect();
    Ok(ary_new(names))
}

// ---- Symbol ------------------------------------------------------------------------------
/// Symbol#to_s / #id2name: a chilled String (3.4+).
fn sym_to_s_chilled(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let v = sym_s(s);
    jdruby_gc::fl_set(v, jdruby_runtime::entry::FL_CHILLED_SYM);
    Ok(v)
}
/// al3: Symbol#start_with?/end_with? on the Symbol's bytes when the Symbol and
/// every argument are ASCII-only Strings of an ASCII-compatible encoding (no
/// String copy of the Symbol; Rails ordered_options.rb: 57 Strings per
/// request). None: the general path (Regexp, to_str, encodings, multibyte).
/// JDRUBY_SYM_AFFIX=0: always the general path.
fn sym_affix(s: Value, a: &[Value], start: bool) -> Option<Value> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_SYM_AFFIX").as_deref() != Ok("0")) {
        return None;
    }
    let sb = sym_bytes(s);
    if !sb.is_ascii() || sym_enc(s).is_some() || !a.iter().all(|&p| is_string(p) && matches!(str_enc(p), ENC_UTF8 | ENC_ASCII | ENC_BINARY) && crate::string::bytes(p).is_ascii()) {
        return None;
    }
    Some(bool_v(a.iter().any(|&p| {
        let pb: &[u8] = crate::string::bytes(p);
        if start { sb.starts_with(pb) } else { sb.ends_with(pb) }
    })))
}
fn sym_s(s: Value) -> Value {
    let v = str_new(sym_bytes(s));
    set_kbits(v, symbol_encoding(s));
    v
}
/// Symbol#to_proc with CRuby's sym_proc_cache: a small direct-mapped cache (Array of
/// [sym, proc] in the hidden global `$%sym_procs`), so `:x.to_proc.equal?(:x.to_proc)` and
/// repeated `map(&:x)` allocate nothing (sqlite3/GC.stat allocation checks).
fn sym_to_proc_cached(s: Value) -> Value {
    const N: usize = 256;
    let mut cache = gvar_raw("$%sym_procs");
    if !is_array(cache) {
        cache = ary_new(vec![Value::NIL; 2 * N]);
        gvar_define("$%sym_procs", cache, None, None);
    }
    let i = ((s.0 >> 3) as usize).wrapping_mul(0x9e37_79b9) % N;
    let a = ary(cache);
    if a.len() == 2 * N && a[2 * i] == s && !a[2 * i + 1].is_nil() {
        return a[2 * i + 1];
    }
    let p = sym_to_proc(s);
    let a = ary(cache);
    if a.len() == 2 * N {
        a[2 * i] = s;
        a[2 * i + 1] = p;
        wb(cache, s);
        wb(cache, p);
    }
    p
}
fn y_cmp(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !a[0].is_static_sym() {
        return Ok(Value::NIL);
    }
    Ok(Value::fixnum(sym_bytes(s).cmp(sym_bytes(a[0])) as i64))
}
fn via_string(th: &mut Thread, s: Value, name: &str, a: &[Value], b: Value) -> R {
    let st = sym_s(s);
    let r = call_blk(th, st, intern(name), a, b)?;
    Ok(if is_string(r) { intern_bytes(&rstr(r).s) } else { r })
}

pub fn init() {
    fn p_eq(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
        let o = a[0];
        if s == o {
            return Ok(Value::TRUE);
        }
        if !is_kind(o, Kind::Proc) || class_of(s) != class_of(o) {
            return Ok(Value::FALSE);
        }
        let (x, y) = (rproc(s), rproc(o));
        let same_env = if x.env.is_nil() {
            y.env.is_nil() && x.extra.is_fixnum() && x.extra == y.extra
        } else {
            x.env == y.env
        };
        let same = !x.meta.is_null() && x.meta == y.meta && same_env && x.self_ == y.self_ && x.lambda == y.lambda;
        Ok(bool_v(same))
    }
    let c = &vm().c;
    let p = c.proc_;
    // compat12: copy with self = the argument (lib/jdruby/ractor.rb shareable_proc self:)
    def_private(p, "__jd_with_self", 1, |_, s, a, _| {
        if rproc(s).native.is_some() {
            return Ok(s);
        }
        let q = proc_dup(s);
        rproc(q).self_ = a[0];
        wb(q, a[0]);
        Ok(q)
    });
    // compat11: rb_undef_alloc_func (allocate raises TypeError, not NoMethodError)
    def_s(p, "allocate", 0, |th, s, _, _| Err(th.type_error(format!("allocator undefined for {}", class_name(s)))));
    def_s(p, "new", -1, |th, s, a, b| {
        if b.is_nil() {
            return Err(th.arg_error("tried to create Proc object without a block"));
        }
        if s == vm().c.proc_ {
            if !a.is_empty() {
                return Err(raise_argc(th, a.len(), 0, 0));
            }
            return Ok(b);
        }
        // a subclass: a copy of the block's proc of that class, then #initialize(*args);
        // a proc already of exactly that class is reused (proc_new, compat12)
        let np = if obj_class(b) == s {
            b
        } else {
            let np = proc_dup(b);
            hdr(np).class = s;
            wb(np, s);
            np
        };
        call_blk(th, np, intern("initialize"), a, b)?;
        Ok(np)
    });
    // al2: p_call accepts flat keywords (runtime call.rs kwflat_callee)
    jdruby_runtime::call::kwflat_builtin(p_call);
    for (n, ar, f) in [
        ("call", -1, p_call as RFn),
        ("()", -1, p_call),
        ("yield", -1, p_call),
        ("[]", -1, p_call),
        ("===", -1, p_call),
        ("to_proc", 0, |_, s, _, _| Ok(s)),
        ("lambda?", 0, |_, s, _, _| Ok(bool_v(rproc(s).lambda))),
        ("arity", 0, |_, s, _, _| Ok(Value::fixnum(proc_arity(s) as i64))),
        ("parameters", -1, p_parameters),
        // compat9: outer locals the block uses (lowering), for Ractor.new's isolation check
        ("__jd_outer_vars", 0, |_, s, _, _| Ok(ary_new(proc_outer_names(rproc(s).meta).iter().map(|n| intern(n)).collect()))),
        ("curry", -1, p_curry),
        (">>", 1, |th, s, a, _| p_compose(th, s, a, true)),
        ("<<", 1, |th, s, a, _| p_compose(th, s, a, false)),
        ("inspect", 0, p_inspect),
        ("to_s", 0, p_inspect),
        ("hash", 0, identity_hash),
        // CRuby rb_proc_eq: same class, same block body, same captured env/self, same lambda-ness
        ("==", 1, p_eq),
        ("eql?", 1, p_eq),
        ("binding", 0, |th, s, _, _| {
            if ivar_get(s, intern("__ractor_shareable")).truthy() {
                return Err(th.arg_error("Can't create Binding from isolated Proc"));
            }
            let p = rproc(s);
            if p.native.is_some_and(|f| f as usize == curry_call as *const () as usize) {
                return Err(th.arg_error("Can't create Binding from C level Proc"));
            }
            // `p.env` is the env of the creating scope (the block's own env
            // exists only while it runs): describe it with the meta of the
            // nearest environment owner or enclosing eval.
            let em = if p.meta.is_null() { p.meta } else { unsafe { (*p.meta).parent } };
            // compat12: a Method#to_proc proc binds the method's receiver
            let self_ = if p.native.is_some() && typed::<MethodObj>(p.extra).is_some() { mo(p.extra).recv } else { p.self_ };
            let b = binding_new(self_, p.env, em, p.cref);
            // A Proc's binding belongs to its home frame for $~, super
            // and yield, including after the original method returned.
            let blk = block_escape(p.outer_blk);
            let binding = binding_payload(b).unwrap();
            binding.svar = p.home;
            binding.method = p.home_me;
            binding.blk = blk;
            binding.isolated_yield = p.isolated_yield;
            wb(b, p.home_me);
            wb(b, blk);
            if !p.meta.is_null() {
                let f = str_from(meta_file(p.meta));
                let sl = ary_new(vec![f, Value::fixnum(unsafe { (*p.meta).line } as i64)]);
                ivar_set_raw(b, intern("__srcloc"), sl);
            }
            Ok(b)
        }),
        ("source_location", 0, |th, s, _, _| { let p = rproc(s); if p.meta.is_null() && p.extra.is_heap() && typed::<MethodObj>(p.extra).is_some() { return call_str(th, p.extra, "source_location", &[]); } Ok(if p.meta.is_null() { Value::NIL } else { ary_new(vec![str_from(meta_file(p.meta)), Value::fixnum(unsafe { (*p.meta).line } as i64)]) }) }),
        ("ruby2_keywords", 0, |_, s, _, _| Ok(s)),
    ] {
        def(p, n, ar, f);
    }
    for k in [c.method, c.unbound_method] {
        undef_method(singleton_class_of(k).unwrap(), sym::NEW);
        def(k, "arity", 0, |_, s, _, _| Ok(Value::fixnum(me_arity(mo(s).me) as i64)));
        def(k, "name", 0, |_, s, _, _| Ok(mo(s).name));
        def(k, "original_name", 0, |_, s, _, _| Ok(rme(mo(s).me).orig_name));
        def(k, "owner", 0, |_, s, _, _| Ok(mo(s).owner));
        def(k, "super_method", 0, m_super_method);
        def(k, "parameters", 0, m_parameters);
        def(k, "inspect", 0, m_inspect);
        def(k, "to_s", 0, m_inspect);
        def(k, "source_location", 0, |_, s, _, _| { let mm = rme(mo(s).me).meta(); Ok(if mm.is_null() { Value::NIL } else { ary_new(vec![str_from(meta_file(mm)), Value::fixnum(unsafe { (*mm).line } as i64)]) }) });
        // CRuby: same class of method object, same definition (aliases included);
        // Method additionally needs the identical receiver, UnboundMethod ignores
        // the class it was fetched from.
        def(k, "==", 1, method_eq);
        def(k, "eql?", 1, method_eq);
        def(k, "hash", 0, |_, s, _, _| {
            let m = rme(mo(s).me);
            let h = (m.owner.0 >> 3) ^ (m.func as usize as u64).rotate_left(17) ^ m.rfn.map_or(0, |f| f as usize as u64) ^ (m.meta() as u64);
            Ok(Value::fixnum((jdruby_runtime::fx::mix(h) >> 2) as i64 & FIXNUM_MAX))
        });
    }
    let m = c.method;
    def(m, "call", -1, m_call);
    def(m, "()", -1, m_call);
    def(m, "[]", -1, m_call);
    def(m, "===", -1, m_call);
    def(m, "to_proc", 0, m_to_proc);
    def(m, "receiver", 0, |_, s, _, _| Ok(mo(s).recv));
    def(m, "unbind", 0, |_, s, _, _| {
        let o = mo(s);
        Ok(inline_new(vm().c.unbound_method, Kind::Method, MethodObj { recv: o.owner, bound: false, ..o.clone() }))
    });
    def(m, "curry", -1, |th, s, a, b| { let p = m_to_proc(th, s, &[], b)?; p_curry(th, p, a, b) });
    def(m, ">>", 1, |th, s, a, b| { let p = m_to_proc(th, s, &[], b)?; p_compose(th, p, a, true) });
    def(m, "<<", 1, |th, s, a, b| { let p = m_to_proc(th, s, &[], b)?; p_compose(th, p, a, false) });
    let u = c.unbound_method;
    def(u, "bind", 1, |th, s, a, _| {
        check_bind(th, s, a[0])?;
        let o = mo(s);
        Ok(inline_new(vm().c.method, Kind::Method, MethodObj { recv: a[0], bound: true, ..o.clone() }))
    });
    def(u, "bind_call", -1, |th, s, a, b| {
        let kw = th.take_kw();
        if a.is_empty() {
            return Err(raise_argc(th, 0, 1, -1));
        }
        check_bind(th, s, a[0])?;
        let me = mo(s).me;
        invoke(th, a[0], me, &a[1..], b, kw)
    });
    let bd = c.binding;
    undef_method(singleton_class_of(bd).unwrap(), sym::NEW);
    def(bd, "receiver", 0, |th, s, _, _| Ok(bpay(th, s)?.self_));
    def(bd, "source_location", 0, |_, s, _, _| {
        let v = ivar_get(s, intern("__srcloc"));
        Ok(if is_array(v) { ary_new(ary_ref(v).to_vec()) } else { Value::NIL })
    });
    def(bd, "local_variable_get", 1, b_lv_get);
    def(bd, "local_variable_set", 2, b_lv_set);
    def(bd, "local_variable_defined?", 1, |th, s, a, _| { let n = lv_name(th, a[0])?; bpay(th, s)?; Ok(bool_v(binding_local_get(s, n).is_some())) });
    def(bd, "local_variables", 0, b_locals);
    def(bd, "implicit_parameters", 0, b_implicit_params);
    def(bd, "implicit_parameter_get", 1, b_implicit_get);
    def(bd, "implicit_parameter_defined?", 1, b_implicit_defined);
    // The IRB gem supplies Binding#irb. Resolve it on first use and
    // forward to the actual method in the original binding.
    def(bd, "irb", -1, |th, s, a, b| {
        let kw = th.take_kw();
        let name = intern("irb");
        let before = find_method(vm().c.binding, name);
        call_str(th, vm().main_obj, "require", &[str_from("irb")])?;
        let after = find_method(vm().c.binding, name);
        if after == before || after.is_none() {
            return Err(th.raise(vm().c.load_error, "irb did not define Binding#irb"));
        }
        call_kw(th, s, name, a, b, kw)
    });
    def(bd, "eval", -1, |th, s, a, _| { check_args(th, a, 1, 3)?; let me = bpay(th, s)?.self_; crate::kernel::eval_string(th, a[0], me, None, s, argo(a, 1), argo(a, 2)) });
    // Symbol
    let y = c.symbol;
    include_module(main_thread(), y, c.comparable).ok();
    undef_method(singleton_class_of(y).unwrap(), sym::NEW);
    def_s(y, "all_symbols", 0, |_, _, _, _| Ok(ary_new((0..sym_count()).map(|i| Value::static_sym(i as u64)).collect())));
    for (n, ar, f) in [
        ("to_s", 0, sym_to_s_chilled as RFn),
        ("id2name", 0, sym_to_s_chilled),
        ("name", 0, |th, s, _, _| {
            // one frozen String per Symbol (hidden Hash on Symbol)
            let y = vm().c.symbol;
            let key = intern("__names");
            let mut h = ivar_get(y, key);
            if !is_hash(h) {
                h = hash_new();
                ivar_set_raw(y, key, h);
            }
            if let Some(v) = hash_get(th, h, s)? {
                return Ok(v);
            }
            let v = freeze(sym_s(s));
            hash_set(th, h, s, v)?;
            Ok(v)
        }),
        ("to_sym", 0, |_, s, _, _| Ok(s)),
        ("to_proc", 0, |_, s, _, _| Ok(sym_to_proc_cached(s))),
        ("inspect", 0, |_, s, _, _| Ok(str_from_vec(sym_inspect(s).into_bytes(), inspect_encoding()))),
        ("length", 0, |_, s, _, _| Ok(usz(crate::string::char_count(sym_s(s))))),
        ("<=>", 1, y_cmp),
        ("==", 1, |_, s, a, _| Ok(bool_v(s == a[0]))),
        ("===", 1, |_, s, a, _| Ok(bool_v(s == a[0]))),
        ("hash", 0, |_, s, _, _| Ok(Value::fixnum((jdruby_runtime::fx::mix(s.0) >> 2) as i64))),
        ("casecmp", 1, |th, s, a, _| { if !a[0].is_static_sym() { return Ok(Value::NIL); } let o = sym_s(a[0]); let me = sym_s(s); call_str(th, me, "casecmp", &[o]) }),
        ("casecmp?", 1, |th, s, a, _| { if !a[0].is_static_sym() { return Ok(Value::NIL); } let o = sym_s(a[0]); let me = sym_s(s); call_str(th, me, "casecmp?", &[o]) }),
        ("upcase", -1, |th, s, a, b| via_string(th, s, "upcase", a, b)),
        ("downcase", -1, |th, s, a, b| via_string(th, s, "downcase", a, b)),
        ("capitalize", -1, |th, s, a, b| via_string(th, s, "capitalize", a, b)),
        ("swapcase", -1, |th, s, a, b| via_string(th, s, "swapcase", a, b)),
        ("succ", 0, |th, s, a, b| via_string(th, s, "succ", a, b)),
        ("next", 0, |th, s, a, b| via_string(th, s, "succ", a, b)),
        ("[]", -1, |th, s, a, b| { let st = sym_s(s); call_blk(th, st, sym::AREF, a, b) }),
        ("slice", -1, |th, s, a, b| { let st = sym_s(s); call_blk(th, st, sym::AREF, a, b) }),
        ("start_with?", -1, |th, s, a, b| { if let Some(r) = sym_affix(s, a, true) { return Ok(r); } let st = sym_s(s); call_blk(th, st, intern("start_with?"), a, b) }),
        ("end_with?", -1, |th, s, a, b| { if let Some(r) = sym_affix(s, a, false) { return Ok(r); } let st = sym_s(s); call_blk(th, st, intern("end_with?"), a, b) }),
        ("=~", 1, |th, s, a, b| { let st = sym_s(s); call_blk(th, st, sym::MATCH, a, b) }),
        ("match", -1, |th, s, a, b| { let st = sym_s(s); call_blk(th, st, intern("match"), a, b) }),
        ("match?", -1, |th, s, a, b| { let st = sym_s(s); call_blk(th, st, intern("match?"), a, b) }),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(sym_bytes(s).is_empty()))),
        ("encoding", 0, |_, s, _, _| Ok(crate::string::enc_object(symbol_encoding(s)))),
    ] {
        def(y, n, ar, f);
    }
    def_alias(y, "===", "==");
    def_alias(y, "size", "length");
    def_alias(y, "intern", "to_sym");
}
