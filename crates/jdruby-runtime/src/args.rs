//! Ruby 4.0 argument binding for compiled methods/blocks (`jd_rt_bind_args`).
use crate::*;

thread_local! {
    /// al1: (args ptr, len, source Array) of a call whose args are exactly a
    /// cloned splat (call.rs send_flags); read and cleared by the next
    /// `bind_args` with a rest param, matched by pointer. JDRUBY_SPLAT_REST=0 off.
    pub static SPLAT_HINT: std::cell::Cell<(*const Value, usize, Value)> = const { std::cell::Cell::new((std::ptr::null(), 0, Value::NIL)) };
}
thread_local! {
    static KWFLAT: std::cell::RefCell<std::collections::HashMap<u64, Option<&'static [Value]>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}
/// al1: flat keyword marker. A literal-keyword call `f(a, k: v, j: w)` is
/// lowered as args `[a, v, w, :"\x01k\x01j"]` with CALL_KWARGS (lower.rs
/// args): the last arg is a static Symbol whose name is the key names, each
/// preceded by 0x01. Returns the key Symbols (cached per marker).
pub fn kwflat_names(v: Value) -> Option<&'static [Value]> {
    if !v.is_static_sym() {
        return None;
    }
    // cpx3: direct-mapped cache in front of the SipHash map (the map lookup ran
    // up to four times per keyword call: 1.4% of a Rails request).
    // JDRUBY_KWFLAT_CACHE=0: map only.
    let slot = (v.0 ^ (v.0 >> 7) ^ (v.0 >> 15)) as usize & (KWFLAT_FAST_N - 1);
    let fast = kwflat_fast_on();
    if fast {
        let (k, r) = KWFLAT_FAST.with(|c| c[slot].get());
        if k == v.0 {
            return r;
        }
    }
    let r = kwflat_names_slow(v);
    if fast {
        KWFLAT_FAST.with(|c| c[slot].set((v.0, r)));
    }
    r
}
const KWFLAT_FAST_N: usize = 64;
thread_local! {
    static KWFLAT_FAST: [std::cell::Cell<(u64, Option<&'static [Value]>)>; KWFLAT_FAST_N] = const { [const { std::cell::Cell::new((0, None)) }; KWFLAT_FAST_N] };
}
fn kwflat_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_KWFLAT_CACHE").as_deref() != Ok("0"))
}
#[inline(never)]
fn kwflat_names_slow(v: Value) -> Option<&'static [Value]> {
    KWFLAT.with(|c| {
        if let Some(r) = c.borrow().get(&v.0) {
            return *r;
        }
        let b = sym_bytes(v);
        let r: Option<&'static [Value]> = if b == [2u8] {
            Some(&[])
        } else if b.len() > 1 && b[0] == 1 {
            let names: Vec<Value> = b[1..].split(|&x| x == 1).map(intern_bytes).collect();
            Some(Box::leak(names.into_boxed_slice()))
        } else {
            None
        };
        c.borrow_mut().insert(v.0, r);
        r
    })
}
/// Is `args` a flat-keyword argument list (kw flag set by the caller)?
/// Also the borrowed form `[.., h, :"\x02"]` (`f(**h)`: h passed as is,
/// never written: readers copy it).
#[inline]
pub fn is_kwflat(args: &[Value]) -> bool {
    match args.last() {
        Some(&v) => v.is_static_sym() && kwflat_names(v).is_some_and(|n| args.len() >= 2 || !n.is_empty()),
        None => false,
    }
}
/// al2: number of positional args before the flat keywords of `args` (is_kwflat).
pub fn kwflat_npos(args: &[Value]) -> usize {
    let n = kwflat_names(args[args.len() - 1]).unwrap().len();
    args.len() - if n == 0 { 2 } else { 1 + n }
}
/// The borrowed `**h` operand as a Hash (nil = none), CRuby's to_hash rules.
pub fn kw_borrowed(th: &mut Thread, h: Value) -> R<Option<Value>> {
    if h.is_nil() {
        return Ok(None);
    }
    match check_hash(th, h)? {
        Some(x) => Ok(Some(x)),
        None => Err(th.type_error(format!("no implicit conversion of {} into Hash", class_name(obj_class(h))))),
    }
}
/// The keyword Hash of flat keywords `args` (`[.., v1..vn, MARK]`), a new
/// Hash; None for a borrowed empty/nil one (no keywords at all).
pub fn kwflat_to_hash(th: &mut Thread, args: &[Value]) -> R<Option<Value>> {
    let names = kwflat_names(args[args.len() - 1]).unwrap();
    if names.is_empty() {
        let src = match kw_borrowed(th, args[args.len() - 2])? {
            Some(s) if hash_len(s) > 0 => s,
            _ => return Ok(None),
        };
        let h = hash_with_capacity(hash_len(src));
        for (k, v) in hash_pairs(src) {
            hash_set(th, h, k, v)?;
        }
        return Ok(Some(h));
    }
    let vals = &args[args.len() - 1 - names.len()..args.len() - 1];
    let h = hash_with_capacity(names.len());
    for (k, v) in names.iter().zip(vals) {
        hash_set(th, h, *k, *v)?;
    }
    Ok(Some(h))
}
/// `args` with the flat keywords replaced by their Hash (the old calling
/// convention, for every callee but bind_args), and whether keywords remain.
/// The Hash is rooted in the caller's innermost root_scope.
pub fn kwflat_to_args(th: &mut Thread, args: &[Value]) -> R<(Vec<Value>, bool)> {
    let n = kwflat_names(args[args.len() - 1]).unwrap().len();
    let cut = if n == 0 { 2 } else { 1 + n };
    let h = kwflat_to_hash(th, args)?;
    let mut v = args[..args.len() - cut].to_vec();
    if let Some(h) = h {
        v.push(root(h));
    }
    Ok((v, h.is_some()))
}
pub fn splat_rest_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_SPLAT_REST").map_or(true, |v| v != "0"))
}
/// yj8: `JDRUBY_FWD_SHARED=0`: every `(...)` call gets its own empty `*`/`**`.
fn fwd_shared() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_FWD_SHARED").as_deref() != Ok("0"))
}
/// Shared frozen empty Array (0) / Hash (1) of `(...)` methods (vm roots,
/// pinned: never moved).
pub fn fwd_empty(which: usize) -> Value {
    static IX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let i = *IX.get_or_init(|| {
        let a = freeze(ary_new(vec![]));
        let h = freeze(hash_new());
        jdruby_gc::pin_permanent(a);
        jdruby_gc::pin_permanent(h);
        let i = vm().roots.len();
        add_root(a);
        add_root(h);
        i
    });
    vm().roots[i + which]
}
fn kw_list(names: &[Value]) -> String {
    names.iter().map(|n| format!(":{}", sym_str(*n))).collect::<Vec<_>>().join(", ")
}
fn kw_list_plain(names: &[Value]) -> String {
    names.iter().map(|n| sym_str(*n).to_string()).collect::<Vec<_>>().join(", ")
}

/// Is this frame's function strict about arity (method or lambda)?
pub fn frame_is_strict(fr: *mut Frame, meta: &FuncMeta) -> bool {
    match meta.kind {
        FuncKind::Block => {
            if !fr.is_null() {
                let d = unsafe { (*fr).data };
                if is_proc(d) {
                    return rproc(d).lambda;
                }
            }
            false
        }
        _ => true,
    }
}

/// Binds `args` into `locals` according to `meta.params`.
/// `kw`: the call passed keywords (last arg is the keyword Hash).
pub fn bind_args(th: &mut Thread, fr: *mut Frame, meta: &FuncMeta, args: &[Value], kw: bool, locals: *mut Value) -> R<()> {
    let ps = &meta.params;
    let strict = frame_is_strict(fr, meta);
    let set = |i: usize, v: Value| unsafe { *locals.add(i) = v };
    let accepts_kw = ps.kw_count > 0 || ps.kwrest_slot >= 0;
    // fast path: only required/optional positional params, no keywords
    if !kw && !accepts_kw && ps.rest_slot < 0 && ps.post == 0 && ps.flags & PARAM_NO_KWARGS == 0 {
        let (req, opt, n) = (ps.req as usize, ps.opt as usize, args.len());
        let autosplat = !strict && n == 1 && (ps.flags & PARAM_BLOCK_AUTOSPLAT != 0 || req + opt > 1);
        if !autosplat && n >= req && n <= req + opt {
            for (i, &a) in args.iter().enumerate() {
                set(i, a);
            }
            for i in n..req + opt {
                set(i, Value::UNDEF);
            }
            if ps.block_slot >= 0 {
                let b = if fr.is_null() { Value::NIL } else { unsafe { (*fr).blk } };
                set(ps.block_slot as usize, b);
            }
            return Ok(());
        }
    }
    // al1: borrow the caller's args; copy only when padded or auto-splatted
    let mut pos: std::borrow::Cow<[Value]> = std::borrow::Cow::Borrowed(args);
    let mut kwh: Option<Value> = None;
    // al1: flat keywords `[.., v1..vn, MARK]` (kwflat_names): read in place
    // by name, no Hash; a callee without keyword params gets the Hash
    let mut kwf: Option<(&'static [Value], &[Value])> = None;
    let mut kwborrow = false;
    if kw && is_kwflat(args) {
        let names = kwflat_names(args[args.len() - 1]).unwrap();
        if accepts_kw && ps.flags & PARAM_NO_KWARGS == 0 {
            if names.is_empty() {
                // `f(**h)`: h read in place (a **rest param copies it)
                kwh = kw_borrowed(th, args[args.len() - 2])?;
                kwborrow = true;
                pos = std::borrow::Cow::Borrowed(&args[..args.len() - 2]);
            } else {
                let end = args.len() - 1 - names.len();
                kwf = Some((names, &args[end..args.len() - 1]));
                pos = std::borrow::Cow::Borrowed(&args[..end]);
            }
        } else {
            let _g = root_scope();
            let (v, k) = kwflat_to_args(th, args)?;
            return bind_args(th, fr, meta, &v, k, locals);
        }
    }
    if kw && kwf.is_none() && !kwborrow && !pos.is_empty() && is_hash(*pos.last().unwrap()) {
        let h = *pos.last().unwrap();
        if ps.flags & PARAM_NO_KWARGS != 0 {
            if hash_len(h) > 0 {
                return Err(th.arg_error("no keywords accepted"));
            }
            pos = std::borrow::Cow::Borrowed(&args[..args.len() - 1]);
        } else if accepts_kw {
            kwh = Some(h);
            pos = std::borrow::Cow::Borrowed(&args[..args.len() - 1]);
        } else if hash_len(h) == 0 {
            pos = std::borrow::Cow::Borrowed(&args[..args.len() - 1]);
        }
    }
    let req = ps.req as usize;
    let post = ps.post as usize;
    let opt = ps.opt as usize;
    let has_rest = ps.rest_slot >= 0;
    // block auto-splat
    if !strict && pos.len() == 1 && (ps.flags & PARAM_BLOCK_AUTOSPLAT != 0 || req + post + opt > 1 || has_rest && req + post > 0) {
        if let Some(a) = check_ary(th, pos[0])? {
            pos = std::borrow::Cow::Owned(ary(a).clone());
            if accepts_kw && kwh.is_none() {
                // a trailing hash in an auto-splatted array is positional in 3.x
            }
        }
    }
    let n = pos.len();
    let min = req + post;
    if strict {
        if n < min || !has_rest && n > min + opt {
            let mut msg = arity_msg(n, min, if has_rest { -1 } else { (min + opt) as isize });
            // al2: CRuby (vm_args.c argument_arity_error) lists the required
            // keywords whether or not keywords were passed
            if ps.kw_required > 0 {
                let names: Vec<Value> = (0..ps.kw_required as usize).map(|i| Value(unsafe { *ps.kw_names.add(i) })).collect();
                msg.pop();
                msg.push_str(&format!("; required keyword{}: {})", if names.len() > 1 { "s" } else { "" }, kw_list_plain(&names)));
            }
            return Err(th.arg_error(msg));
        }
    } else {
        // procs: pad with nil / drop extras
        if n < min {
            pos.to_mut().resize(min, Value::NIL);
        } else if !has_rest && n > min + opt {
            pos.to_mut().truncate(min + opt);
        }
    }
    let n = pos.len();
    let nopt = (n - min).min(opt);
    for i in 0..req {
        set(i, pos[i]);
    }
    for i in 0..opt {
        set(req + i, if i < nopt { pos[req + i] } else { Value::UNDEF });
    }
    let rest_start = req + nopt;
    let rest_end = n - post;
    // yj8: the hidden `*`/`**` of a `(...)` method are read only by
    // forwarding (lower.rs args, zsuper): empty ones share one frozen object
    let fwd = ps.flags & PARAM_FORWARD_ALL != 0 && fwd_shared();
    if has_rest {
        // al1: rest taken straight from a splatted Array (send_flags hint): a
        // copy-on-write view, no element copy
        let h = SPLAT_HINT.with(|c| c.replace((std::ptr::null(), 0, Value::NIL)));
        let r = if let (std::borrow::Cow::Borrowed(_), true) = (&pos, h.0 == args.as_ptr() && rest_end > rest_start && rest_end <= h.1 && is_array(h.2) && ary_ref(h.2).len() == h.1 && ary_ref(h.2)[rest_start] == args[rest_start] && ary_ref(h.2)[rest_end - 1] == args[rest_end - 1]) {
            ary_sub_shared(h.2, rest_start, rest_end - rest_start, vm().c.array)
        } else if rest_end > rest_start {
            ary_new(pos[rest_start..rest_end].to_vec())
        } else if fwd {
            fwd_empty(0)
        } else {
            ary_new(Vec::new())
        };
        set(ps.rest_slot as usize, r);
    }
    let post_slot = req + opt + has_rest as usize;
    for i in 0..post {
        set(post_slot + i, pos[rest_end + i]);
    }
    // keywords
    let kw_slot = post_slot + post;
    if accepts_kw {
        // cpx3: the callee's keyword names read in place (Value is a transparent u64)
        let names: &[Value] = if ps.kw_count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ps.kw_names as *const Value, ps.kw_count as usize) } };
        let mut missing = Vec::new();
        let empty_kw = kwh.map_or(kwf.is_none(), |h| hash_len(h) == 0);
        let rest_h = if ps.kwrest_slot >= 0 { Some(if fwd && empty_kw { fwd_empty(1) } else { hash_new() }) } else { None };
        // al1: a borrowed `**h` into `**rest` is a dup of h (CRuby 4: keeps
        // compare_by_identity and the default/default_proc)
        if let (true, Some(rh), Some(src)) = (kwborrow && !(fwd && empty_kw), rest_h, kwh) {
            rhash(rh).h.cmp_id = rhash(src).h.cmp_id;
            rhash(rh).h.default = rhash(src).h.default;
            rhash(rh).h.default_proc = rhash(src).h.default_proc;
            wb(rh, rhash(src).h.default);
            wb(rh, rhash(src).h.default_proc);
        }
        let mut used = 0usize;
        for (i, &name) in names.iter().enumerate() {
            let v = match kwh {
                Some(h) => hash_get(th, h, name)?,
                None => kwf.and_then(|(nm, vals)| nm.iter().position(|&x| x == name).map(|j| vals[j])),
            };
            match v {
                Some(v) => {
                    used += 1;
                    set(kw_slot + i, v);
                }
                None => {
                    if i < ps.kw_required as usize {
                        missing.push(name);
                    }
                    set(kw_slot + i, Value::UNDEF);
                }
            }
        }
        if !missing.is_empty() {
            return Err(th.arg_error(format!("missing keyword{}: {}", if missing.len() > 1 { "s" } else { "" }, kw_list(&missing))));
        }
        if let Some(h) = kwh {
            if used < hash_len(h) {
                let mut unknown = Vec::new();
                for (k, v) in hash_pairs(h) {
                    if names.contains(&k) {
                        continue;
                    }
                    match rest_h {
                        Some(rh) => hash_set(th, rh, k, v)?,
                        None => unknown.push(k),
                    }
                }
                if !unknown.is_empty() {
                    if !strict {
                        // procs ignore unknown keywords? No: Ruby raises for procs too.
                    }
                    let parts: R<Vec<String>> = unknown.iter().map(|k| inspect_str(th, *k)).collect();
                    let parts = parts?;
                    return Err(th.arg_error(format!("unknown keyword{}: {}", if parts.len() > 1 { "s" } else { "" }, parts.join(", "))));
                }
            }
        }
        if let Some((nm, vals)) = kwf {
            if used < nm.len() {
                let mut unknown = Vec::new();
                for (j, &k) in nm.iter().enumerate() {
                    if names.contains(&k) {
                        continue;
                    }
                    match rest_h {
                        Some(rh) => hash_set(th, rh, k, vals[j])?,
                        None => unknown.push(k),
                    }
                }
                if !unknown.is_empty() {
                    let parts: R<Vec<String>> = unknown.iter().map(|k| inspect_str(th, *k)).collect();
                    let parts = parts?;
                    return Err(th.arg_error(format!("unknown keyword{}: {}", if parts.len() > 1 { "s" } else { "" }, parts.join(", "))));
                }
            }
        }
        if let Some(rh) = rest_h {
            set(ps.kwrest_slot as usize, rh);
        }
    }
    if ps.block_slot >= 0 {
        let b = if fr.is_null() { Value::NIL } else { unsafe { (*fr).blk } };
        set(ps.block_slot as usize, b);
    }
    Ok(())
}
