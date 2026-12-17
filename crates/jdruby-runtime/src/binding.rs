//! Binding objects: receiver, environment chain, lexical scope and the
//! FuncMeta of every env in the chain (for local names).
//!
//! `Bind.metas[i]` describes the i-th env of the chain starting at
//! `Bind.env` (innermost first). It starts from the creating function's
//! meta and its `FuncMeta.parent` links; `binding_adopt` pushes the env of
//! an eval that defined new locals, so later evals on the same binding see
//! them (`binding_info` then reports one more innermost scope).
use crate::*;
use jdruby_gc::Visitor;

pub struct Bind {
    pub self_: Value,
    /// Innermost env (or nil).
    pub env: Value,
    /// Meta of the function owning `env` (null if unknown).
    pub meta: *const FuncMeta,
    /// Lexical scope for def/constants (nil = the eval caller's).
    pub cref: Value,
    /// Meta per env of the chain, innermost first (see module doc).
    pub metas: Vec<*const FuncMeta>,
    /// Block of the method lexically enclosing the creating frame (target of
    /// `yield` in code evaluated on this binding; nil = none).
    pub blk: Value,
    /// yj8: frame holding $~/$_ for code evaluated on this binding (CRuby:
    /// the svar of the binding's local EP): the lexical method frame of the
    /// creator (null = none). Not traced; may be dead: checked against the
    /// live frame chain before use (`binding_svar_home`).
    pub svar: *mut Frame,
}
impl Payload for Bind {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.self_);
        v.visit_slot(&mut self.env);
        v.visit_slot(&mut self.cref);
        v.visit_slot(&mut self.blk);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Bind { self_: self.self_, env: self.env, meta: self.meta, cref: self.cref, metas: self.metas.clone(), blk: self.blk, svar: self.svar }))
    }
}
/// Block that `yield` inside code evaluated on binding `b` targets (nil if
/// none or `b` is not a Binding). Eval hooks pass it as the entry's block.
pub fn binding_block(b: Value) -> Value {
    binding_payload(b).map_or(Value::NIL, |p| p.blk)
}

fn metas_for(env: Value, meta: *const FuncMeta) -> Vec<*const FuncMeta> {
    let mut out = Vec::new();
    // yj7: functions without env slots own no Env (skip them, e.g. a
    // block that only calls `binding`)
    let skip = |mut m: *const FuncMeta| unsafe {
        while !m.is_null() && (*m).env_slots == 0 && !(*m).parent.is_null() {
            m = (*m).parent;
        }
        m
    };
    let (mut e, mut m) = (env, skip(meta));
    while e.is_heap() && out.len() < 100_000 {
        out.push(m);
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        m = if m.is_null() { m } else { skip(unsafe { (*m).parent }) };
    }
    out
}

/// New Binding for `self_`, innermost `env` owned by the function `meta`.
pub fn binding_new(self_: Value, env: Value, meta: *const FuncMeta, cref: Value) -> Value {
    let metas = metas_for(env, meta);
    typed_new(vm().c.binding, Kind::Binding, Box::new(Bind { self_, env, meta, cref, metas, blk: Value::NIL, svar: std::ptr::null_mut() }))
}
/// Binding of frame `fr` (null = top level of the main object).
pub fn binding_of_frame(fr: *mut Frame) -> Value {
    if fr.is_null() {
        return binding_new(vm().main_obj, Value::NIL, std::ptr::null(), Value::NIL);
    }
    let (s, env, meta) = unsafe { ((*fr).self_, (*fr).env, (*fr).meta) };
    // yj7: a block frame without own Env: the binding starts at the
    // block's captured Env (was nil: outer locals invisible)
    let env = if !env.is_heap() && crate::call::is_block_frame(unsafe { &*fr }) { rproc(unsafe { (*fr).data }).env } else { env };
    // yj7: a Binding never points at a frame Env
    let env = crate::call::env_escape(env);
    let blk = crate::call::block_escape(crate::call::frame_block(fr));
    let b = binding_new(s, env, meta, cref_of(fr));
    binding_payload(b).unwrap().svar = svar_home_of(fr);
    if blk.is_heap() {
        // b is fresh (young): a plain store needs no barrier beyond wb
        binding_payload(b).unwrap().blk = blk;
        wb(b, blk);
    }
    b
}
/// yj8: the frame whose $~/$_ code running in frame `fr` uses, as recorded
/// at creation time (a block's or binding-eval's home; else `fr`). Not
/// checked for liveness.
pub fn svar_home_of(fr: *mut Frame) -> *mut Frame {
    if fr.is_null() {
        return fr;
    }
    let f = unsafe { &*fr };
    if !f.meta.is_null() && is_proc(f.data) {
        let k = unsafe { (*f.meta).kind };
        let p = rproc(f.data);
        if matches!(k, FuncKind::Block) || (matches!(k, FuncKind::Eval) && p.home != p.creator && !p.home.is_null()) {
            return p.home;
        }
    }
    fr
}
/// yj8: eval on `binding`: the eval's data proc takes the binding's $~
/// frame as home when that frame is still live (CRuby: svar on the
/// binding's local EP), so `binding.eval("$~ = m")` sets the creator's $~.
/// Off with `JDRUBY_BINDING_SVAR=0`.
pub fn binding_svar_home(th: &Thread, binding: Value, data: Value) {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OFF.get_or_init(|| std::env::var("JDRUBY_BINDING_SVAR").as_deref() == Ok("0")) || !is_proc(data) {
        return;
    }
    let Some(b) = binding_payload(binding) else { return };
    let h = b.svar;
    if h.is_null() || h == rproc(data).home {
        return;
    }
    let mut g = th.head.frame;
    while !g.is_null() {
        if g == h {
            rproc(data).home = h;
            return;
        }
        g = unsafe { (*g).prev };
    }
}
pub fn binding_payload(b: Value) -> Option<&'static mut Bind> {
    if is_kind(b, Kind::Binding) { typed::<Bind>(b) } else { None }
}

fn env_len(e: Value) -> usize {
    unsafe { (*(e.as_ptr() as *const EnvHead)).len as usize }
}
fn env_slot(e: Value, i: usize) -> *mut Value {
    unsafe { (e.as_ptr() as *mut u8).add(ENV_SLOTS_OFFSET + 8 * i) as *mut Value }
}
/// Slot names (symbol Values) of an env described by `m` (len = env length).
fn names_of(m: *const FuncMeta, len: usize) -> Vec<Value> {
    let mut out = vec![Value::NIL; len];
    if m.is_null() {
        return out;
    }
    let m = unsafe { &*m };
    if m.env_names.is_null() {
        return out;
    }
    for (i, o) in out.iter_mut().enumerate().take(m.env_slots as usize) {
        *o = Value(unsafe { *m.env_names.add(i) });
    }
    out
}

/// `(env, cref, scopes)` of a Binding: scopes has one entry per env of the
/// chain, OUTERMOST first, innermost = the binding's env; each entry lists
/// the slot names in slot order ("" for unnamed slots).
pub fn binding_info(b: Value) -> Option<(Value, Value, Vec<Vec<String>>)> {
    let p = binding_payload(b)?;
    let mut scopes = Vec::new();
    let mut e = p.env;
    let mut i = 0;
    while e.is_heap() {
        let m = p.metas.get(i).copied().unwrap_or(std::ptr::null());
        let names = names_of(m, env_len(e));
        scopes.push(names.iter().map(|&n| if n.is_static_sym() { sym_str(n).to_string() } else { String::new() }).collect());
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        i += 1;
    }
    scopes.reverse();
    Some((p.env, p.cref, scopes))
}
/// Scopes of a function's lexical chain (outermost first), from
/// `FuncMeta.parent`; one entry per env-owning function.
pub fn binding_scopes(meta: *const FuncMeta) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut m = meta;
    while !m.is_null() {
        let mm = unsafe { &*m };
        out.push(names_of(m, mm.env_slots as usize).iter().map(|&n| if n.is_static_sym() { sym_str(n).to_string() } else { String::new() }).collect());
        m = mm.parent;
    }
    out.reverse();
    out
}
/// After an eval on `b` created `env` (parent = the binding's env) for the
/// eval function `meta`: later evals and `local_variable_get` see its locals.
pub fn binding_adopt(b: Value, env: Value, meta: *const FuncMeta) {
    if let Some(p) = binding_payload(b) {
        if env.is_heap() && env != p.env {
            p.env = env;
            p.meta = meta;
            p.metas.insert(0, meta);
            wb(b, env);
        }
    }
}
/// Address of local `name` (a Symbol) visible from the binding, innermost first.
pub fn binding_local_slot(b: Value, name: Value) -> Option<*mut Value> {
    let p = binding_payload(b)?;
    let mut e = p.env;
    let mut i = 0;
    while e.is_heap() {
        let m = p.metas.get(i).copied().unwrap_or(std::ptr::null());
        if let Some(k) = names_of(m, env_len(e)).iter().position(|&n| n == name) {
            return Some(env_slot(e, k));
        }
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        i += 1;
    }
    None
}
pub fn binding_local_get(b: Value, name: Value) -> Option<Value> {
    binding_local_slot(b, name).map(|p| {
        let v = unsafe { *p };
        if v.is_undef() { Value::NIL } else { v }
    })
}
/// Sets a local; a name not visible yet gets a new 1-slot env adopted by the
/// binding (visible to later `local_variable_get` and evals).
pub fn binding_local_set(b: Value, name: Value, v: Value) {
    if let Some(slot) = binding_local_slot(b, name) {
        unsafe { *slot = v };
        // the env holding the slot is reachable from b; remember conservatively
        let mut e = binding_payload(b).unwrap().env;
        while e.is_heap() {
            remember_obj(e);
            e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        }
        let _ = v;
        return;
    }
    let p = binding_payload(b).unwrap();
    let env = unsafe { jd_rt_env_new(std::ptr::null_mut(), p.env, 1) };
    unsafe { *env_slot(env, 0) = v };
    wb(env, v);
    let names: &'static [u64] = Box::leak(vec![name.0].into_boxed_slice());
    let m: &'static FuncMeta = Box::leak(Box::new(FuncMeta {
        name: StrRef { ptr: std::ptr::null(), len: 0 },
        file: std::ptr::null(),
        line: 0,
        kind: FuncKind::Eval,
        params: unsafe { std::mem::zeroed() },
        env_slots: 1,
        env_names: names.as_ptr(),
        flags: FUNC_FULL_ENV,
        param_names: std::ptr::null(),
        parent: p.meta,
    }));
    binding_adopt(b, env, m);
}
/// Names of all locals visible from the binding (innermost first, unique).
pub fn binding_local_names(b: Value) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(p) = binding_payload(b) else { return out };
    let mut e = p.env;
    let mut i = 0;
    while e.is_heap() {
        let m = p.metas.get(i).copied().unwrap_or(std::ptr::null());
        for n in names_of(m, env_len(e)) {
            if n.is_static_sym() && !out.contains(&n) {
                let s = sym_str(n);
                if !s.is_empty() && !s.starts_with('%') && !s.starts_with('*') && !s.starts_with('&') {
                    out.push(n);
                }
            }
        }
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        i += 1;
    }
    out
}

/// compat9: outer locals a block/lambda uses (lowering's `Program::outer_names`), keyed by the
/// function's meta; registered by the interpreter when a module (or a lazy body) loads.
/// A second key by source shape: tier-2 code has its own copy of each meta (codegen emit.rs),
/// so a Proc made there is found by (file, line, name, kind, env size, req, opt).
type OuterTabs = (std::collections::HashMap<usize, Box<[String]>>, std::collections::HashMap<String, Box<[String]>>);
static OUTER_NAMES: std::sync::Mutex<Option<OuterTabs>> = std::sync::Mutex::new(None);
fn outer_sig(meta: *const FuncMeta) -> String {
    let m = unsafe { &*meta };
    let name: &[u8] = if m.name.ptr.is_null() || m.name.len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(m.name.ptr, m.name.len) } };
    outer_sig_of(&meta_file(meta), m.line, &String::from_utf8_lossy(name), m.kind as u8, m.env_slots, m.params.req, m.params.opt)
}
pub fn outer_sig_of(file: &str, line: u32, name: &str, kind: u8, env: u32, req: u32, opt: u32) -> String {
    format!("{file}:{line}:{name}:{kind}:{env}:{req}:{opt}")
}
/// For code compiled ahead of the interpreter (the main script at tiers 1/2): by shape only.
pub fn outer_names_set_sig(sig: String, names: &[String]) {
    let mut g = OUTER_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(Default::default).1.insert(sig, names.into());
}
pub fn outer_names_set(meta: *const FuncMeta, names: &[String]) {
    let sig = outer_sig(meta);
    let mut g = OUTER_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let t = g.get_or_insert_with(Default::default);
    t.0.insert(meta as usize, names.into());
    t.1.insert(sig, names.into());
}
/// Names for `meta` (empty: none recorded, e.g. a body compiled ahead of time).
pub fn proc_outer_names(meta: *const FuncMeta) -> Vec<String> {
    if meta.is_null() {
        return vec![];
    }
    {
        let g = OUTER_NAMES.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            None => return vec![],
            Some(t) => {
                if let Some(v) = t.0.get(&(meta as usize)) {
                    return v.to_vec();
                }
            }
        }
    }
    let sig = outer_sig(meta);
    let g = OUTER_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|t| t.1.get(&sig)).map(|v| v.to_vec()).unwrap_or_default()
}
