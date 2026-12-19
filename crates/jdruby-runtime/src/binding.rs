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
    /// Innermost lexical function, possibly without its own env.
    pub meta: *const FuncMeta,
    /// Lexical scope for def/constants (nil = the eval caller's).
    pub cref: Value,
    /// Meta per env of the chain, innermost first (see module doc).
    pub metas: Vec<*const FuncMeta>,
    /// Block of the method lexically enclosing the creating frame (target of
    /// `yield` in code evaluated on this binding; nil = none).
    pub blk: Value,
    /// Lexical targets of super and return in an eval on this binding.
    pub method: Value,
    pub lambda: Value,
    /// The binding belongs to a Proc isolated from its lexical method.
    /// A method without locals has no environment to carry this bit.
    pub isolated_yield: bool,
    /// yj8: frame holding $~/$_ for code evaluated on this binding (CRuby:
    /// the svar of the binding's local EP): the lexical method frame of the
    /// creator (null = none). Not traced; may be dead: checked against the
    /// live frame chain before use (`binding_svar_home`).
    pub svar: *mut Frame,
    /// Captured at the top level itself, not inside a block whose home
    /// happens to be the main frame.
    pub top_level_return: bool,
}
impl Payload for Bind {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.self_);
        v.visit_slot(&mut self.env);
        v.visit_slot(&mut self.cref);
        v.visit_slot(&mut self.blk);
        v.visit_slot(&mut self.method);
        v.visit_slot(&mut self.lambda);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Bind { self_: self.self_, env: self.env, meta: self.meta, cref: self.cref, metas: self.metas.clone(), blk: self.blk, method: self.method, lambda: self.lambda, isolated_yield: self.isolated_yield, svar: self.svar, top_level_return: self.top_level_return }))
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
    let top_level_return = !meta.is_null() && unsafe { (*meta).kind } == FuncKind::Top;
    typed_new(vm().c.binding, Kind::Binding, Box::new(Bind { self_, env, meta, cref, metas, blk: Value::NIL, method: Value::NIL, lambda: Value::NIL, isolated_yield: false, svar: std::ptr::null_mut(), top_level_return }))
}
/// Binding of frame `fr` (null = top level of the main object).
pub fn binding_of_frame(fr: *mut Frame) -> Value {
    if fr.is_null() {
        return binding_new(vm().main_obj, Value::NIL, std::ptr::null(), Value::NIL);
    }
    let (s, env, meta, data) = unsafe { ((*fr).self_, (*fr).env, (*fr).meta, (*fr).data) };
    // Blocks and eval roots without locals start at the same outer env
    // that was passed to this particular activation.
    let captured = !meta.is_null() && matches!(unsafe { (*meta).kind }, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval);
    let env = if !env.is_heap() && captured && is_proc(data) { rproc(data).env } else { env };
    // yj7: a Binding never points at a frame Env
    let env = crate::call::env_escape(env);
    let blk = crate::call::block_escape(crate::call::frame_block(fr));
    let b = binding_new(s, env, meta, cref_of(fr));
    binding_payload(b).unwrap().svar = svar_home_of(fr);
    let method = frame_me(fr);
    let lambda = if is_proc(data) {
        binding_payload(b).unwrap().isolated_yield = rproc(data).isolated_yield;
        if rproc(data).lambda { block_escape(data) } else { rproc(data).home_lambda }
    } else {
        Value::NIL
    };
    binding_payload(b).unwrap().method = method;
    binding_payload(b).unwrap().lambda = lambda;
    wb(b, method);
    wb(b, lambda);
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
        if matches!(k, FuncKind::Block | FuncKind::Lambda) || (matches!(k, FuncKind::Eval) && p.home != p.creator && !p.home.is_null()) {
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
    if !is_proc(data) {
        return;
    }
    let Some(b) = binding_payload(binding) else { return };
    rproc(data).home_me = b.method;
    rproc(data).home_lambda = b.lambda;
    rproc(data).outer_blk = b.blk;
    rproc(data).isolated_yield = b.isolated_yield;
    rproc(data).extra = binding;
    wb(data, b.method);
    wb(data, b.lambda);
    wb(data, b.blk);
    wb(data, binding);
    if *OFF.get_or_init(|| std::env::var("JDRUBY_BINDING_SVAR").as_deref() == Ok("0")) {
        return;
    }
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

/// Detach the active eval's binding on both normal and exceptional exits.
/// Bare super and return consult it only while the eval frame is live.
/// Escaping Procs keep the frame's data for identity plus their own env.
/// Keeping the Binding too would pin locals introduced by future evals.
pub fn binding_finish_eval(data: Value, binding: Value, env: Value, meta: *const FuncMeta) {
    if !binding.is_nil() {
        rproc(data).extra = Value::NIL;
        if env.is_heap() {
            binding_adopt(binding, env, meta);
        }
    }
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
    binding_eval_info(b).map(|(env, cref, scopes, _)| (env, cref, scopes))
}
// Isolated outer environments retain names and slot positions for
// statically compiled accesses. Binding must not expose them. Eval needs
// their names to distinguish forbidden accesses from method calls.
const ENV_ISOLATED: u64 = 1 << 34;
pub fn isolate_env_chain(mut env: Value) {
    while env.is_heap() {
        debug_assert!(is_kind(env, Kind::Env) && hdr(env).flags & FL_STACK == 0);
        set_kbits(env, kbits(env) | (ENV_ISOLATED >> FL_KIND_SHIFT));
        env = unsafe { (*(env.as_ptr() as *const EnvHead)).parent };
    }
}
pub fn binding_eval_info(b: Value) -> Option<(Value, Value, Vec<Vec<String>>, usize)> {
    let p = binding_payload(b)?;
    let mut scopes = Vec::new();
    let mut e = p.env;
    let mut isolated = 0;
    let mut i = 0;
    while e.is_heap() {
        isolated += (hdr(e).flags & ENV_ISOLATED != 0) as usize;
        let m = p.metas.get(i).copied().unwrap_or(std::ptr::null());
        let names = names_of(m, env_len(e));
        scopes.push(names.iter().map(|&n| if n.is_static_sym() { sym_str(n).to_string() } else { String::new() }).collect());
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        i += 1;
    }
    scopes.reverse();
    Some((p.env, p.cref, scopes, isolated))
}

/// An observed JIT activation has an interpreter FuncMeta with the same
/// lexical scope. The executable and its traced counterpart must agree on
/// later captures by eval, even when a Proc predates the TracePoint.
pub fn binding_trace_alias(observed: *const FuncMeta, compiled: *const FuncMeta) {
    vm().eval_aliases.insert(observed as usize, compiled as usize);
}
fn eval_key(meta: *const FuncMeta) -> usize {
    let key = meta as usize;
    vm().eval_aliases.get(&key).copied().unwrap_or(key)
}

/// Compile-time assignments and outer-variable references belong to the
/// lexical function, including when eval runs on an isolated environment.
pub fn binding_eval_accesses(binding: Value, accesses: &[Option<(usize, usize, bool)>]) {
    if accesses.is_empty() {
        return;
    }
    let Some(p) = binding_payload(binding) else { return };
    for &access in accesses {
        let Some((depth, slot, write)) = access else {
            // Yield captures the enclosing method's implicit block even
            // when the method has no named locals or heap environment.
            let mut function = p.meta;
            while let Some(f) = unsafe { function.as_ref() } {
                match f.kind {
                    FuncKind::Block | FuncKind::Lambda => {
                        let key = eval_key(function);
                        let names = vm().eval_captures.entry(key).or_default();
                        remember_outer(names, "yield", false);
                    }
                    FuncKind::Eval => {}
                    _ => break,
                }
                function = f.parent;
            }
            continue;
        };
        let Some(&meta) = p.metas.get(depth) else { continue };
        let Some(owner) = (unsafe { meta.as_ref() }) else { continue };
        if slot >= owner.env_slots as usize || owner.env_names.is_null() {
            continue;
        }
        if write {
            let key = eval_key(meta);
            let count = vm().eval_writes.entry((key, slot)).or_default();
            *count = (*count + 1).min(2);
        }
        // A Proc with no local env can still use eval on the env of
        // its creator. Start at the executing function, not metas[0].
        let mut function = p.meta;
        while !function.is_null() && function != meta {
            let f = unsafe { &*function };
            if matches!(f.kind, FuncKind::Block | FuncKind::Lambda) {
                let symbol = Value(unsafe { *owner.env_names.add(slot) });
                if symbol.is_static_sym() {
                    let key = eval_key(function);
                    let names = vm().eval_captures.entry(key).or_default();
                    remember_outer(names, sym_str(symbol), write);
                }
            }
            function = f.parent;
        }
    }
}

/// Scopes of a function's lexical chain (outermost first), from
/// `FuncMeta.parent`; one entry per env-owning function.
pub fn binding_scopes(meta: *const FuncMeta) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut m = meta;
    while !m.is_null() {
        let mm = unsafe { &*m };
        if mm.env_slots != 0 {
            out.push(names_of(m, mm.env_slots as usize).iter().map(|&n| if n.is_static_sym() { sym_str(n).to_string() } else { String::new() }).collect());
        }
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
/// The innermost declaration owns both the value and its assignment
/// state. A shadowing block parameter has a distinct FuncMeta and slot.
fn binding_slot(b: Value, name: Value) -> Option<(*mut Value, *const FuncMeta, usize)> {
    let p = binding_payload(b)?;
    let mut e = p.env;
    let mut i = 0;
    while e.is_heap() && hdr(e).flags & ENV_ISOLATED == 0 {
        let m = p.metas.get(i).copied().unwrap_or(std::ptr::null());
        if let Some(k) = names_of(m, env_len(e)).iter().position(|&n| n == name) {
            return Some((env_slot(e, k), m, k));
        }
        e = unsafe { (*(e.as_ptr() as *const EnvHead)).parent };
        i += 1;
    }
    None
}

/// Address of local `name` (a Symbol) visible from the binding, innermost first.
pub fn binding_local_slot(b: Value, name: Value) -> Option<*mut Value> {
    binding_slot(b, name).map(|entry| entry.0)
}

/// A closure created by eval was lowered without the assignment history
/// of its binding's locals. Consult the owner and include later eval writes.
pub fn binding_capture(b: Value, name: Value, mut assignments: u8) -> Option<(Value, u8)> {
    let (ptr, meta, slot) = binding_slot(b, name)?;
    let m = unsafe { meta.as_ref() }?;
    if m.flags & FUNC_ENV_WRITES != 0 {
        // Both back ends emit the same number of words for the owner's
        // env_slots. binding_slot already checked the name at this slot.
        let mut table = unsafe { m.env_names.add(m.env_slots as usize) };
        if m.flags & FUNC_OUTER_VARS != 0 {
            table = unsafe { table.add(1 + *table as usize) };
        }
        let word = unsafe { *table.add(slot / ENV_WRITES_PER_WORD) };
        assignments = decode_env_write(word, slot);
    }
    if !vm().eval_writes.is_empty() {
        let key = eval_key(meta);
        let extra = vm().eval_writes.get(&(key, slot)).copied().unwrap_or(0);
        assignments = assignments.saturating_add(extra);
    }
    let value = unsafe { *ptr };
    Some((if value.is_undef() { Value::NIL } else { value }, assignments))
}

pub fn binding_local_get(b: Value, name: Value) -> Option<Value> {
    binding_local_slot(b, name).map(|p| {
        let v = unsafe { *p };
        if v.is_undef() { Value::NIL } else { v }
    })
}

/// A bare super in eval has no enclosing method AST. Forward the current
/// values of its binding's parameters in declaration order, as the lowerer
/// does for a statically enclosed super.
pub fn eval_super(th: &mut Thread, fr: *mut Frame, binding: Value, me: Value, blk: Value, flags: u64) -> R {
    let Some(meta) = (unsafe { rme(me).meta().as_ref() }) else {
        return super_call(th, fr, &[], blk, flags);
    };
    let ps = &meta.params;
    let param = |i: usize| {
        let name = if !meta.param_names.is_null() {
            Value(unsafe { *meta.param_names.add(i) })
        } else if i < meta.env_slots as usize && !meta.env_names.is_null() {
            Value(unsafe { *meta.env_names.add(i) })
        } else {
            return Value::NIL;
        };
        binding_local_get(binding, name).unwrap_or(Value::NIL)
    };
    let mut pos: Vec<Value> = (0..(ps.req + ps.opt) as usize).map(param).collect();
    if ps.rest_slot >= 0 {
        let rest = param(ps.rest_slot as usize);
        if is_array(rest) {
            pos.extend_from_slice(ary_ref(rest));
        } else if !rest.is_nil() {
            pos.push(rest);
        }
    }
    let post = (ps.req + ps.opt) as usize + (ps.rest_slot >= 0) as usize;
    pos.extend((post..post + ps.post as usize).map(param));
    let _g = root_scope();
    let mut flags = flags & !CALL_ZSUPER;
    if ps.kw_count > 0 || ps.kwrest_slot >= 0 {
        let kw = root(hash_new());
        for i in 0..ps.kw_count as usize {
            let name = Value(unsafe { *ps.kw_names.add(i) });
            hash_set(th, kw, name, binding_local_get(binding, name).unwrap_or(Value::NIL))?;
        }
        if ps.kwrest_slot >= 0 {
            let rest = param(ps.kwrest_slot as usize);
            if is_hash(rest) {
                for (name, val) in hash_pairs(rest) {
                    hash_set(th, kw, name, val)?;
                }
            }
        }
        if hash_len(kw) != 0 {
            pos.push(kw);
            flags |= CALL_KWARGS;
        }
    }
    super_call(th, fr, &pos, blk, flags)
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
    binding_add_locals(b, &[(name, v)]);
}

/// Introduce one lexical scope. Reuse the metadata for later activations
/// of the same method, particularly for bindings captured by TracePoint.
pub fn binding_add_locals(b: Value, locals: &[(Value, Value)]) {
    if locals.is_empty() {
        return;
    }
    thread_local! {
        static METAS: std::cell::RefCell<std::collections::HashMap<(usize, Vec<u64>), *const FuncMeta>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let p = binding_payload(b).unwrap();
    let env = unsafe { jd_rt_env_new(std::ptr::null_mut(), p.env, locals.len() as _) };
    for (i, &(_, v)) in locals.iter().enumerate() {
        unsafe { *env_slot(env, i) = v };
        wb(env, v);
    }
    let names: Vec<_> = locals.iter().map(|(name, _)| name.0).collect();
    let m = METAS.with(|tab| {
        let mut tab = tab.borrow_mut();
        let key = (p.meta as usize, names);
        if let Some(&meta) = tab.get(&key) {
            return meta;
        }
        // FuncMeta and its symbol array have the same lifetime as ordinary
        // compiled metadata. Dynamic evals retain the parent pointer.
        let slots = Box::leak(key.1.clone().into_boxed_slice());
        let meta = Box::into_raw(Box::new(FuncMeta {
            name: StrRef { ptr: std::ptr::null(), len: 0 },
            file: std::ptr::null(),
            line: 0,
            kind: FuncKind::Eval,
            params: unsafe { std::mem::zeroed() },
            env_slots: slots.len() as u32,
            env_names: slots.as_ptr(),
            flags: FUNC_FULL_ENV,
            param_names: std::ptr::null(),
            parent: p.meta,
        })) as *const FuncMeta;
        tab.insert(key, meta);
        meta
    });
    binding_adopt(b, env, m);
}
/// Names of all locals visible from the binding (innermost first, unique).
pub fn binding_local_names(b: Value) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(p) = binding_payload(b) else { return out };
    let mut e = p.env;
    let mut i = 0;
    while e.is_heap() && hdr(e).flags & ENV_ISOLATED == 0 {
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

/// (name, written by this closure, assignments in owner), matching Program::outer_names.
pub type OuterVariable = (String, bool, u8);

/// Visible captures of this particular block, including later eval accesses.
pub fn proc_outer_names(meta: *const FuncMeta) -> Vec<String> {
    proc_outer_variables(meta).into_iter().map(|(name, _, _)| name).collect()
}
pub fn proc_outer_variables(meta: *const FuncMeta) -> Vec<OuterVariable> {
    let mut names = static_outer_variables(meta);
    let key = eval_key(meta);
    if let Some(extra) = vm().eval_captures.get(&key) {
        for (name, write, _) in extra {
            remember_outer(&mut names, name, *write);
        }
    }
    names
}
fn remember_outer(names: &mut Vec<OuterVariable>, name: &str, write: bool) {
    if let Some((_, written, _)) = names.iter_mut().find(|(n, _, _)| n == name) {
        *written |= write;
    } else {
        names.push((name.to_string(), write, 1));
    }
}
fn static_outer_variables(meta: *const FuncMeta) -> Vec<OuterVariable> {
    let Some(m) = (unsafe { meta.as_ref() }) else { return vec![] };
    if m.flags & FUNC_OUTER_VARS == 0 {
        return vec![];
    }
    // Both the interpreter and LLVM populate this suffix before calling
    // any function. It has the same lifetime as the immutable FuncMeta.
    let captures = unsafe {
        let count = m.env_names.add(m.env_slots as usize);
        std::slice::from_raw_parts(count.add(1), *count as usize)
    };
    captures.iter().map(|&word| {
        let (symbol, write, assignments) = decode_outer_var(word);
        (sym_str(symbol).to_owned(), write, assignments)
    }).collect()
}
