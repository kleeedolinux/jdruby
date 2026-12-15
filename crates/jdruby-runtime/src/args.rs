//! Ruby 4.0 argument binding for compiled methods/blocks (`jd_rt_bind_args`).
use crate::*;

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
    let mut pos: Vec<Value> = args.to_vec();
    let mut kwh: Option<Value> = None;
    if kw && !pos.is_empty() && is_hash(*pos.last().unwrap()) {
        let h = *pos.last().unwrap();
        if ps.flags & PARAM_NO_KWARGS != 0 {
            if hash_len(h) > 0 {
                return Err(th.arg_error("no keywords accepted"));
            }
            pos.pop();
        } else if accepts_kw {
            kwh = Some(h);
            pos.pop();
        } else if hash_len(h) == 0 {
            pos.pop();
        }
    }
    let req = ps.req as usize;
    let post = ps.post as usize;
    let opt = ps.opt as usize;
    let has_rest = ps.rest_slot >= 0;
    // block auto-splat
    if !strict && pos.len() == 1 && (ps.flags & PARAM_BLOCK_AUTOSPLAT != 0 || req + post + opt > 1 || has_rest && req + post > 0) {
        if let Some(a) = check_ary(th, pos[0])? {
            pos = ary(a).clone();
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
            if ps.kw_required > 0 && kwh.is_none() {
                let names: Vec<Value> = (0..ps.kw_required as usize).map(|i| Value(unsafe { *ps.kw_names.add(i) })).collect();
                msg.pop();
                msg.push_str(&format!("; required keyword{}: {})", if names.len() > 1 { "s" } else { "" }, kw_list_plain(&names)));
            }
            return Err(th.arg_error(msg));
        }
    } else {
        // procs: pad with nil / drop extras
        if n < min {
            pos.resize(min, Value::NIL);
        } else if !has_rest && n > min + opt {
            pos.truncate(min + opt);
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
    if has_rest {
        let r = if rest_end > rest_start { pos[rest_start..rest_end].to_vec() } else { Vec::new() };
        set(ps.rest_slot as usize, ary_new(r));
    }
    let post_slot = req + opt + has_rest as usize;
    for i in 0..post {
        set(post_slot + i, pos[rest_end + i]);
    }
    // keywords
    let kw_slot = post_slot + post;
    if accepts_kw {
        let names: Vec<Value> = (0..ps.kw_count as usize).map(|i| Value(unsafe { *ps.kw_names.add(i) })).collect();
        let mut missing = Vec::new();
        let rest_h = if ps.kwrest_slot >= 0 { Some(hash_new()) } else { None };
        let mut used = 0usize;
        for (i, &name) in names.iter().enumerate() {
            let v = match kwh {
                Some(h) => hash_get(th, h, name)?,
                None => None,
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
