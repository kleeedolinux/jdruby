//! Struct.
use crate::util::*;
use jdruby_gc::Visitor;
use jdruby_runtime::*;

/// Struct / Data instance fields. yj9: an obj.rs InlinePayload (no Box,
/// no Vec, no finalizer): up to SD_INLINE fields inline, more in a hidden
/// Value buffer (`ext`, INT_IVBUF; stores into it are barriered: `set`).
const SD_INLINE: usize = 4;
pub struct StructData {
    n: usize,
    ext: Value,
    inl: [Value; SD_INLINE],
}
impl StructData {
    fn new(n: usize) -> StructData {
        let ext = if n > SD_INLINE {
            let b = ivbuf_grow(Value::FALSE, n);
            for i in 0..n {
                unsafe { *ivbuf_slots(b).add(i) = Value::NIL };
            }
            b
        } else {
            Value::NIL
        };
        StructData { n, ext, inl: [Value::NIL; SD_INLINE] }
    }
    /// The field values (valid while the Struct lives; store with `set`).
    pub fn vals(&self) -> &'static [Value] {
        unsafe {
            if self.ext.is_heap() {
                std::slice::from_raw_parts(ivbuf_slots(self.ext), self.n)
            } else {
                std::slice::from_raw_parts(self.inl.as_ptr(), self.n)
            }
        }
    }
    /// Stores field `i` (the owner was remembered by `typed`; an out-of-line
    /// buffer gets its own barrier).
    pub fn set(&mut self, i: usize, v: Value) {
        assert!(i < self.n);
        if self.ext.is_heap() {
            unsafe { *ivbuf_slots(self.ext).add(i) = v };
            wb(self.ext, v);
        } else {
            self.inl[i] = v;
        }
    }
}
impl Clone for StructData {
    fn clone(&self) -> StructData {
        let mut c = StructData::new(self.n);
        for (i, &v) in self.vals().iter().enumerate() {
            c.set(i, v);
        }
        c
    }
}
impl Payload for StructData {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.ext);
        for x in self.inl.iter_mut() {
            v.visit_slot(x);
        }
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl InlinePayload for StructData {
    const TAG: u8 = 4;
}
fn sd(v: Value) -> &'static mut StructData {
    typed::<StructData>(v).expect("struct")
}
fn sd_new(c: Value, n: usize) -> Value {
    let d = StructData::new(n);
    inline_new(c, Kind::Struct, d)
}
/// `cls` is a generated struct class (it or a superclass has members).
fn has_members(cls: Value) -> bool {
    let mut c = cls;
    while c.is_heap() {
        if is_array(ivar_get(c, intern("__members__"))) {
            return true;
        }
        c = cdata(c).superclass;
    }
    false
}
pub(crate) fn members_of(cls: Value) -> Vec<Value> {
    let mut c = cls;
    while c.is_heap() {
        let m = ivar_get(c, intern("__members__"));
        if is_array(m) {
            return ary(m).clone();
        }
        c = cdata(c).superclass;
    }
    vec![]
}
/// The member names without a copy (yj9: the attribute readers/writers
/// copied the members Array into a Vec on every call). The members Array
/// is never modified after the class is made; use the slice before any call
/// that could run Ruby code.
fn members_ref(cls: Value) -> &'static [Value] {
    let mut c = cls;
    while c.is_heap() {
        let m = ivar_get(c, intern("__members__"));
        if is_array(m) {
            return ary_ref(m).as_slice();
        }
        c = cdata(c).superclass;
    }
    &[]
}
fn kw_init(cls: Value) -> Value {
    let mut c = cls;
    while c.is_heap() {
        if ivar_defined(c, intern("__kwinit__")) {
            return ivar_get(c, intern("__kwinit__"));
        }
        c = cdata(c).superclass;
    }
    Value::NIL
}
fn st_alloc(_th: &mut Thread, c: Value) -> R {
    let n = members_ref(c).len();
    Ok(sd_new(c, n))
}
fn current_name(th: &Thread) -> Value {
    // the defining name: an alias (alias_method :secret?, :secret) keeps the member
    let me = rme(frame_me(th.frame()));
    if me.orig_name.is_nil() { me.name } else { me.orig_name }
}
fn st_get(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let n = current_name(th);
    let ms = members_ref(obj_class(s));
    let i = ms.iter().position(|&m| m == n).unwrap_or(0);
    Ok(sd(s).vals().get(i).copied().unwrap_or(Value::NIL))
}
fn st_set(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_frozen(th, s)?;
    let n = current_name(th);
    let base = &sym_bytes(n)[..sym_bytes(n).len() - 1];
    let ms = members_ref(obj_class(s));
    let i = ms.iter().position(|&m| sym_bytes(m) == base).unwrap_or(0);
    sd(s).set(i, a[0]);
    wb(s, a[0]);
    Ok(a[0])
}
fn s_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    if c != vm().c.struct_ && has_members(c) {
        let o = st_alloc(th, c)?;
        let mut args = a.clone();
        let has_kw = kw.is_some();
        if let Some(h) = kw {
            args.push(h);
        }
        call_kw(th, o, sym::INITIALIZE, &args, b, has_kw)?;
        return Ok(o);
    }
    let mut names = a.clone();
    let owner_name = class_name(c);
    let mut class_name = None;
    if let Some(&f) = names.first() {
        if f.is_nil() {
            names.remove(0);
        } else if !is_symbol(f) {
            // rb_check_string_type: a String (or to_str) first argument names the class
            let sv = if is_string(f) { Some(f) } else if respond_to(f, intern("to_str"), true) { Some(call_str(th, f, "to_str", &[])?) } else { None };
            if let Some(sv) = sv.filter(|v| is_string(*v)) {
                let n = str_lossy(sv);
                if !n.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase()) || !n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80) {
                    return Err(raise_name_error(th, format!("identifier {} needs to be constant", n), intern(&n), c));
                }
                class_name = Some(n);
                names.remove(0);
            }
        }
    }
    let mut syms = Vec::new();
    for n in names {
        let sname = expect_sym(th, n)?;
        if syms.contains(&sname) {
            return Err(th.arg_error(format!("duplicate member: {}", sym_str(sname))));
        }
        syms.push(sname);
    }
    // `class Opt < Struct; end; Opt.new(:a)` defines a struct class below Opt
    let k = class_new(c);
    if let Some(n) = class_name {
        if const_get_own(c, intern(&n)).is_some() {
            crate::kernel::warn_at_caller(th, &format!("redefining constant {}::{}", owner_name, n), false)?;
        }
        const_set(c, intern(&n), k);
    }
    ivar_set_raw(k, intern("__members__"), ary_new(syms.clone()));
    if let Some(v) = kw_get(th, kw, "keyword_init")? {
        ivar_set_raw(k, intern("__kwinit__"), v);
    }
    cdata(k).alloc = Some(st_alloc);
    for &m in &syms {
        // by symbol bytes: member names need not be UTF-8
        let mut setter = sym_bytes(m).to_vec();
        setter.push(b'=');
        for (name, ar, f) in [(m, 0, st_get as RFn), (intern_bytes(&setter), 1, st_set as RFn)] {
            let me = me_new(k, name, MeKind::Builtin, Visi::Public);
            rme(me).rfn = Some(f);
            rme(me).arity = ar;
            add_method(k, name, me);
        }
    }
    let sc = singleton_class_of(k).unwrap();
    def(sc, "new", -1, s_new);
    def(sc, "[]", -1, s_new);
    def(sc, "members", 0, |_, s, _, _| Ok(ary_new(members_of(s))));
    def(sc, "keyword_init?", 0, |_, s, _, _| { let v = kw_init(s); Ok(if v.is_nil() { v } else { bool_v(v.truthy()) }) });
    if b.truthy() {
        let p = crate::kernel::proc_with_cref(b, k, k);
        call_proc_full(th, p, k, &[k], Value::NIL, false, Value::NIL)?;
    }
    Ok(k)
}
fn st_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let kw = th.take_kw();
    let ms = members_of(obj_class(s));
    let kwi = kw_init(obj_class(s));
    let use_kw = kwi.truthy() || kwi.is_nil() && kw && a.len() == 1;
    if use_kw && !a.is_empty() {
        let h = a[a.len() - 1];
        if !is_hash(h) || a.len() > 1 {
            return Err(raise_argc(th, a.len(), 0, 0));
        }
        let mut unknown = Vec::new();
        for i in 0..ms.len() {
            sd(s).set(i, Value::NIL);
        }
        for (k, v) in hash_pairs(h) {
            let ks = expect_sym(th, k)?;
            match ms.iter().position(|&m| m == ks) {
                Some(i) => {
                    sd(s).set(i, v);
                    wb(s, v);
                }
                None => unknown.push(sym_str(ks).to_string()),
            }
        }
        if !unknown.is_empty() {
            return Err(th.arg_error(format!("unknown keywords: {}", unknown.join(", "))));
        }
        return Ok(Value::NIL);
    }
    if a.len() > ms.len() {
        return Err(th.arg_error("struct size differs"));
    }
    for (i, &v) in a.iter().enumerate() {
        sd(s).set(i, v);
        wb(s, v);
    }
    // compat12 (rb_struct_initialize_m): members without an argument become nil
    for i in a.len()..ms.len() {
        sd(s).set(i, Value::NIL);
    }
    Ok(Value::NIL)
}
fn st_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    with_recursion_guard(th, s, "#<struct #<Class>:...>", |th| {
        let cls = obj_class(s);
        let mut out = String::from("#<struct ");
        // rb_struct_inspect: no name for a struct class nested in an anonymous one
        if let Some(n) = class_name_opt(cls).filter(|n| !n.starts_with('#')) {
            out.push_str(&n);
            out.push(' ');
        }
        let ms = members_of(cls);
        for (i, m) in ms.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(sym_str(*m));
            out.push('=');
            let v = sd(s).vals()[i];
            out.push_str(&inspect_str(th, v)?);
        }
        if ms.is_empty() || class_name_opt(cls).is_some() && ms.is_empty() {
            out = out.trim_end().to_string();
        }
        out.push('>');
        Ok(str_from(out))
    })
}
fn idx(th: &mut Thread, s: Value, k: Value) -> R<usize> {
    let ms = members_of(obj_class(s));
    if k.is_static_sym() || is_string(k) {
        let ks = expect_sym(th, k)?;
        return match ms.iter().position(|&m| m == ks) {
            Some(i) => Ok(i),
            None => Err(raise_name_error(th, format!("no member '{}' in struct", sym_str(ks)), ks, s)),
        };
    }
    let i = expect_int(th, k)?;
    let n = ms.len() as i64;
    let j = if i < 0 { i + n } else { i };
    if j < 0 || j >= n {
        return Err(th.index_error(format!("offset {} too {} for struct(size:{})", i, if i < 0 { "small" } else { "large" }, n)));
    }
    Ok(j as usize)
}
fn st_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if obj_class(s) != obj_class(o) {
        return Ok(Value::FALSE);
    }
    let (x, y) = (sd(s).vals().to_vec(), sd(o).vals().to_vec());
    // rb_exec_recursive_paired: a pair met again while comparing is equal
    crate::array::exec_recursive(s, o, 41, Value::TRUE, || {
        for (p, q) in x.iter().zip(y.iter()) {
            if !rb_eq(th, *p, *q)? {
                return Ok(Value::FALSE);
            }
        }
        Ok(Value::TRUE)
    })
}
fn st_to_h(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let h = hash_new();
    for (m, v) in members_of(obj_class(s)).into_iter().zip(sd(s).vals().to_vec()) {
        if b.truthy() {
            let p = yield_(th, b, &[m, v])?;
            // rb_hash_set_pair: an Array (or #to_ary) of exactly two elements
            let Some(p) = check_ary(th, p)? else {
                return Err(th.type_error(format!("wrong element type {} (expected array)", class_name(obj_class(p)))));
            };
            if ary(p).len() != 2 {
                return Err(th.arg_error(format!("element has wrong array length (expected 2, was {})", ary(p).len())));
            }
            hash_set(th, h, ary(p)[0], ary(p)[1])?;
        } else {
            hash_set(th, h, m, v)?;
        }
    }
    Ok(h)
}

// ---- Data ------------------------------------------------------------------------------
fn d_alloc(_th: &mut Thread, c: Value) -> R {
    let n = members_of(c).len();
    Ok(sd_new(c, n))
}
fn syms_list(v: &[Value]) -> String {
    v.iter().map(|m| format!(":{}", sym_str(*m))).collect::<Vec<_>>().join(", ")
}
fn d_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let ms = members_of(c);
    let o = d_alloc(th, c)?;
    let h = match kw {
        Some(h) if a.is_empty() => h,
        _ => {
            if a.len() > ms.len() {
                return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 0..{})", a.len(), ms.len())));
            }
            let h = hash_new();
            for (m, v) in ms.iter().zip(a.iter()) {
                hash_set(th, h, *m, *v)?;
            }
            if let Some(k) = kw {
                for (x, y) in hash_pairs(k) {
                    hash_set(th, h, x, y)?;
                }
            }
            h
        }
    };
    call_kw(th, o, sym::INITIALIZE, &[h], b, true)?;
    freeze(o);
    Ok(o)
}
fn d_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let ms = members_of(obj_class(s));
    let h = match kw {
        Some(h) => h,
        None if a.is_empty() => hash_new(),
        None if a.len() == 1 && is_hash(a[0]) => a[0],
        None => return Err(raise_argc(th, a.len(), 0, 0)),
    };
    let mut set = vec![false; ms.len()];
    let mut unknown = Vec::new();
    for (k, v) in hash_pairs(h) {
        // rb_data_initialize_m: keys are Symbols, Strings or #to_str objects (TypeError else)
        let (k, ks) = if is_symbol(k) {
            (k, k)
        } else if is_string(k) {
            (k, intern(&str_lossy(k)))
        } else if k.is_heap() && respond_to(k, intern("to_str"), true) {
            let s = expect_str(th, k)?;
            (s, intern(&str_lossy(s)))
        } else {
            let i = inspect_str(th, k)?;
            return Err(th.type_error(format!("{} is not a symbol nor a string", i)));
        };
        match ms.iter().position(|&m| m == ks) {
            Some(i) => {
                sd(s).set(i, v);
                wb(s, v);
                set[i] = true;
            }
            None => unknown.push(k),
        }
    }
    let missing: Vec<Value> = ms.iter().zip(set.iter()).filter(|x| !*x.1).map(|x| *x.0).collect();
    if !missing.is_empty() {
        return Err(th.arg_error(format!("missing keyword{}: {}", if missing.len() > 1 { "s" } else { "" }, syms_list(&missing))));
    }
    if !unknown.is_empty() {
        let list = unknown.iter().map(|k| inspect_str(th, *k)).collect::<R<Vec<_>>>()?.join(", ");
        return Err(th.arg_error(format!("unknown keyword{}: {}", if unknown.len() > 1 { "s" } else { "" }, list)));
    }
    freeze(s);
    Ok(Value::NIL)
}
fn d_define(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let mut syms = Vec::new();
    for &n in a {
        let sname = expect_sym(th, n)?;
        let st = sym_str(sname);
        if st.ends_with('=') {
            return Err(th.arg_error(format!("invalid data member: {}", st)));
        }
        if syms.contains(&sname) {
            return Err(th.arg_error(format!("duplicate member: {}", st)));
        }
        syms.push(sname);
    }
    // Data.define on a subclass of Data makes a subclass of that class
    let k = class_new(if is_kind(c, Kind::Class) { c } else { data_class() });
    ivar_set_raw(k, intern("__members__"), ary_new(syms.clone()));
    cdata(k).alloc = Some(d_alloc);
    for &m in &syms {
        def(k, sym_str(m), 0, st_get);
    }
    let sc = singleton_class_of(k).unwrap();
    def(sc, "new", -1, d_new);
    def(sc, "[]", -1, d_new);
    def(sc, "members", 0, |_, s, _, _| Ok(ary_new(members_of(s))));
    if b.truthy() {
        let p = crate::kernel::proc_with_cref(b, k, k);
        call_proc_full(th, p, k, &[k], Value::NIL, false, Value::NIL)?;
    }
    Ok(k)
}
fn d_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // rb_data_inspect: no name for an anonymous class (nor one nested in one); recursion
    // shows "#<data Name:...>" (the class's to_s when anonymous)
    let cls = obj_class(s);
    let named = class_name_opt(cls).filter(|n| !n.starts_with('#'));
    let rec = format!("#<data {}:...>", named.clone().unwrap_or_else(|| class_name(cls)));
    with_recursion_guard(th, s, &rec, |th| {
        let mut out = String::from("#<data");
        if let Some(n) = named {
            out.push(' ');
            out.push_str(&n);
        }
        let ms = members_of(cls);
        for (i, m) in ms.iter().enumerate() {
            out.push_str(if i > 0 { ", " } else { " " });
            out.push_str(sym_str(*m));
            out.push('=');
            let v = sd(s).vals()[i];
            out.push_str(&inspect_str(th, v)?);
        }
        out.push('>');
        Ok(str_from(out))
    })
}
fn d_eql(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if obj_class(s) != obj_class(o) {
        return Ok(Value::FALSE);
    }
    let (x, y) = (sd(s).vals().to_vec(), sd(o).vals().to_vec());
    crate::array::exec_recursive(s, o, 42, Value::TRUE, || {
        for (p, q) in x.iter().zip(y.iter()) {
            if !call_str(th, *p, "eql?", &[*q])?.truthy() {
                return Ok(Value::FALSE);
            }
        }
        Ok(Value::TRUE)
    })
}
fn d_with(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    if !a.is_empty() {
        return Err(raise_argc(th, a.len(), 0, 0));
    }
    let Some(k) = kw else { return Ok(s) };
    let h = st_to_h(th, s, &[], Value::NIL)?;
    for (x, y) in hash_pairs(k) {
        hash_set(th, h, x, y)?;
    }
    let c = obj_class(s);
    let _ = b;
    let o = d_alloc(th, c)?;
    call_kw(th, o, sym::INITIALIZE, &[h], Value::NIL, true)?;
    freeze(o);
    Ok(o)
}
fn d_keys(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let h = st_to_h(th, s, &[], Value::NIL)?;
    if a[0].is_nil() {
        return Ok(h);
    }
    let want = expect_ary(th, a[0])?;
    let out = hash_new();
    let ms = members_of(obj_class(s));
    for k in ary(want).clone() {
        match ms.iter().position(|&m| m == k) {
            Some(i) => hash_set(th, out, k, sd(s).vals()[i])?,
            None => break,
        };
    }
    Ok(out)
}
static DATA_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn data_class() -> Value {
    Value(DATA_CLASS.load(std::sync::atomic::Ordering::Relaxed))
}
pub fn init_data() {
    let d = define_class("Data", vm().c.object);
    DATA_CLASS.store(d.0, std::sync::atomic::Ordering::Relaxed);
    undef_method(singleton_class_of(d).unwrap(), sym::NEW);
    def_s(d, "define", -1, d_define);
    def_private(d, "initialize", -1, d_init);
    def(d, "members", 0, |_, s, _, _| Ok(ary_new(members_of(obj_class(s)))));
    def(d, "to_h", 0, st_to_h);
    def(d, "deconstruct", 0, |_, s, _, _| Ok(ary_new(sd(s).vals().to_vec())));
    def(d, "deconstruct_keys", 1, data_keys);
    def(d, "==", 1, st_eq);
    def(d, "eql?", 1, d_eql);
    def(d, "hash", 0, |th, s, _, _| { let a = ary_new(sd(s).vals().to_vec()); let h = key_hash(th, a, false)?; Ok(Value::fixnum(((h >> 2) ^ obj_class(s).0 >> 4) as i64 & 0x3fff_ffff_ffff_ffff)) });
    def(d, "inspect", 0, d_inspect);
    def(d, "to_s", 0, d_inspect);
    def(d, "with", -1, d_with);
    // cpx7: CRuby rb_data_init_copy: the copy (dup too) is frozen like the original
    def_private(d, "initialize_copy", 1, |th, s, a, _| {
        if s != a[0] && obj_class(s) != obj_class(a[0]) {
            return Err(th.type_error("initialize_copy should take same class object"));
        }
        freeze(s);
        Ok(s)
    });
    unsafe { jdruby_runtime::obj::STRUCT_SET_HOOK = Some(struct_set_raw) };
}
/// RSTRUCT_SET from C: writes member `i` directly (CRuby writes the T_STRUCT slot; frozen
/// Data instances included: oj's Data loader fills them this way).
fn struct_set_raw(s: Value, i: usize, v: Value) -> bool {
    match typed::<StructData>(s) {
        Some(d) if i < d.vals().len() => {
            d.set(i, v);
            wb(s, v);
            true
        }
        _ => false,
    }
}

/// Struct#deconstruct_keys (CRuby rb_struct_deconstruct_keys): member names
/// (Symbol/String) or positions; stops at the first unknown key.
fn st_keys(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    keys_impl(th, s, a, false)
}
fn data_keys(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    keys_impl(th, s, a, true)
}
fn keys_impl(th: &mut Thread, s: Value, a: &[Value], data: bool) -> R {
    let mems = members_of(obj_class(s));
    let vals = sd(s).vals().to_vec();
    let h = hash_new();
    let keys = a[0];
    if keys.is_nil() {
        for (m, v) in mems.into_iter().zip(vals) {
            hash_set(th, h, m, v)?;
        }
        return Ok(h);
    }
    if !is_array(keys) {
        return Err(th.type_error(format!("wrong argument type {} (expected Array or nil)", class_name(obj_class(keys)))));
    }
    let keys = ary_ref(keys).clone();
    if keys.len() > mems.len() {
        return Ok(h);
    }
    for k in keys {
        let is_name = is_string(k) || k.is_static_sym() || is_symbol(k);
        let k2 = if !is_name && data && respond_to(k, intern("to_str"), true) { call_str(th, k, "to_str", &[])? } else { k };
        if data && !(is_string(k2) || k2.is_static_sym() || is_symbol(k2)) {
            let i = inspect_str(th, k)?;
            return Err(th.type_error(format!("{} is not a symbol nor a string", i)));
        }
        let i = if !is_name && !data {
            let n = if is_integer(k) {
                match int_to_i64(k) {
                    Some(n) => n,
                    None => return Ok(h),
                }
            } else {
                expect_int(th, k)?
            };
            let n = if n < 0 { n + vals.len() as i64 } else { n };
            if n < 0 || n as usize >= vals.len() {
                return Ok(h);
            }
            n as usize
        } else {
            let name = if is_string(k2) { intern(&String::from_utf8_lossy(&rstr(k2).s)) } else { k2 };
            match mems.iter().position(|&m| m == name) {
                Some(i) => i,
                None => return Ok(h),
            }
        };
        hash_set(th, h, k2, vals[i])?;
    }
    Ok(h)
}
pub fn init() {
    init_data();
    let c = &vm().c;
    let st = c.struct_;
    include_module(main_thread(), st, c.enumerable).ok();
    def_s(st, "new", -1, s_new);
    def_private(st, "initialize", -1, st_init);
    def(st, "to_a", 0, |_, s, _, _| Ok(ary_new(sd(s).vals().to_vec())));
    def(st, "deconstruct", 0, |_, s, _, _| Ok(ary_new(sd(s).vals().to_vec())));
    def(st, "values", 0, |_, s, _, _| Ok(ary_new(sd(s).vals().to_vec())));
    def(st, "to_h", 0, st_to_h);
    def(st, "deconstruct_keys", 1, st_keys);
    def(st, "members", 0, |_, s, _, _| Ok(ary_new(members_of(obj_class(s)))));
    def(st, "==", 1, st_eq);
    def(st, "eql?", 1, d_eql);
    // rb_struct_hash mixes in the class: equal values of different Struct classes differ
    // rb_exec_recursive_outer: when a struct is met again while hashing, the OUTERMOST
    // Struct#hash returns one fixed value (so eql? recursive structs hash alike)
    def(st, "hash", 0, |th, s, _, _| {
        thread_local! { static ST_HASH: std::cell::Cell<(u32, bool)> = const { std::cell::Cell::new((0, false)) }; }
        const REC: i64 = 0x5b17;
        let (depth, _) = ST_HASH.with(|c| c.get());
        ST_HASH.with(|c| c.set((depth + 1, c.get().1)));
        let r = crate::array::exec_recursive(s, Value::NIL, 43, None, || { let a = ary_new(sd(s).vals().to_vec()); let h = key_hash(th, a, false)?; Ok(Some(Value::fixnum(((h >> 2) ^ (obj_class(s).0 >> 4)) as i64 & 0x3fff_ffff_ffff_ffff))) });
        let hit = ST_HASH.with(|c| { let (_, h) = c.get(); let h = h || matches!(r, Ok(None)); c.set((depth, if depth == 0 { false } else { h })); h });
        let v = r?;
        Ok(if depth == 0 && hit { Value::fixnum(REC) } else { v.unwrap_or(Value::fixnum(REC)) })
    });
    def(st, "dig", -1, |th, s, a, _| {
        // rb_struct_lookup: an unknown member name gives nil (not a NameError) for dig
        if let Some(&k) = a.first() {
            if is_symbol(k) || is_string(k) {
                let ks = if is_string(k) { intern(&str_lossy(k)) } else { k };
                if !members_of(obj_class(s)).contains(&ks) {
                    return Ok(Value::NIL);
                }
            }
        }
        crate::array::dig(th, s, a)
    });
    def(st, "[]", 1, |th, s, a, _| { let i = idx(th, s, a[0])?; Ok(sd(s).vals()[i]) });
    def(st, "[]=", 2, |th, s, a, _| { check_frozen(th, s)?; let i = idx(th, s, a[0])?; sd(s).set(i, a[1]); wb(s, a[1]); Ok(a[1]) });
    def(st, "each", 0, |th, s, _, b| { need_block!(th, b, s, "each", &[]); for v in sd(s).vals().to_vec() { yield1(th, b, v)?; } Ok(s) });
    def(st, "each_pair", 0, |th, s, _, b| { need_block!(th, b, s, "each_pair", &[]); for (m, v) in members_of(obj_class(s)).into_iter().zip(sd(s).vals().to_vec()) { let pair = ary_new(vec![m, v]); yield1(th, b, pair)?; } Ok(s) });
    def(st, "size", 0, |_, s, _, _| Ok(usz(sd(s).vals().len())));
    def(st, "length", 0, |_, s, _, _| Ok(usz(sd(s).vals().len())));
    def(st, "inspect", 0, st_inspect);
    def(st, "to_s", 0, st_inspect);
    def(st, "values_at", -1, |th, s, a, _| {
        let out = ary_new(vec![]);
        for &k in a {
            if is_range(k) {
                // rb_range_beg_len(..., err = 1): a begin before the start is a RangeError
                let bg = call_str(th, k, "begin", &[])?;
                if bg.is_fixnum() && bg.as_fixnum() + (sd(s).vals().len() as i64) < 0 {
                    let r = inspect_str(th, k)?;
                    return Err(th.raise(vm().c.range_error, &format!("{} out of range", r)));
                }
                let all = ary_new(sd(s).vals().to_vec());
                let part = call_str(th, all, "values_at", &[k])?;
                for v in ary(part).clone() {
                    ary_push(out, v);
                }
                continue;
            }
            let i = expect_int(th, k)?;
            let n = sd(s).vals().len() as i64;
            let j = if i < 0 { i + n } else { i };
            if j < 0 || j >= n {
                return Err(th.index_error(format!("offset {} too {} for struct(size:{})", i, if i < 0 { "small" } else { "large" }, n)));
            }
            ary_push(out, sd(s).vals()[j as usize]);
        }
        Ok(out)
    });
}
