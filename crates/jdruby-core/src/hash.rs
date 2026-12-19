//! Hash.
use crate::util::*;
use jdruby_runtime::*;

fn modify(th: &mut Thread, h: Value) -> R<()> {
    check_frozen(th, h)
}
fn h_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(hash_new_class(c))
}
fn h_init(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    modify(th, s)?;
    if b.truthy() {
        if !a.is_empty() {
            return Err(raise_argc(th, a.len(), 0, 0));
        }
        rhash(s).h.default_proc = b;
        wb(s, b);
    } else {
        check_args(th, &a, 0, 1)?;
        rhash(s).h.default = arg(&a, 0);
        wb(s, arg(&a, 0));
    }
    // compat11: only capacity: is accepted; initialize returns self
    if let Some(h) = kw {
        for (k, _) in hash_pairs(h) {
            if !(is_symbol(k) && sym_str(k) == "capacity") {
                let ks = inspect_str(th, k)?;
                return Err(th.arg_error(format!("unknown keyword: {}", ks)));
            }
        }
    }
    Ok(s)
}
fn h_s_aref(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let h = hash_new_class(c);
    if a.len() == 1 {
        if let Some(src) = check_hash(th, a[0])? {
            if rhash(src).h.cmp_id {
                // Hash[identity_hash] does not keep compare_by_identity: re-insert by eql?
                let _g = root_scope();
                root(h);
                for (k, v) in hash_pairs(src) {
                    hash_set(th, h, k, v)?;
                }
                return Ok(h);
            }
            hash_copy_into(h, src);
            return Ok(h);
        }
        if let Some(arr) = check_ary(th, a[0])? {
            for (i, p) in ary(arr).clone().into_iter().enumerate() {
                let Some(p) = check_ary(th, p)? else {
                    let cn = match p { Value::NIL => "nil".to_string(), Value::TRUE => "true".to_string(), Value::FALSE => "false".to_string(), _ => class_name(obj_class(p)) };
                    return Err(th.arg_error(format!("wrong element type {} at {} (expected array)", cn, i)));
                };
                let v = ary(p).clone();
                if v.is_empty() || v.len() > 2 {
                    return Err(th.arg_error(format!("invalid number of elements ({} for 1..2)", v.len())));
                }
                hash_set(th, h, v[0], v.get(1).copied().unwrap_or(Value::NIL))?;
            }
            return Ok(h);
        }
    }
    if a.len() % 2 != 0 {
        return Err(th.arg_error("odd number of arguments for Hash"));
    }
    for kv in a.chunks(2) {
        hash_set(th, h, kv[0], kv[1])?;
    }
    Ok(h)
}
pub fn hash_inspect(th: &mut Thread, s: Value) -> R {
    if hash_len(s) == 0 {
        return Ok(str_from("{}"));
    }
    with_recursion_guard(th, s, "{...}", |th| {
        let mut out = b"{".to_vec();
        let mut first = true;
        let mut i = 0;
        while let Some(slot) = hash_slot(s, i) {
            i += 1;
            let (k, v) = match slot {
                Some(kv) => kv,
                None => continue,
            };
            if !first {
                out.extend_from_slice(b", ");
            }
            first = false;
            if k.is_static_sym() && key_simple(k) {
                out.extend_from_slice(sym_bytes(k));
                out.extend_from_slice(b": ");
            } else if k.is_static_sym() {
                let ins = sym_inspect(k);
                let body = &ins.as_bytes()[1..];
                if body.first() == Some(&b'"') {
                    out.extend_from_slice(body);
                } else {
                    out.push(b'"');
                    out.extend_from_slice(body);
                    out.push(b'"');
                }
                out.extend_from_slice(b": ");
            } else {
                append_inspect(th, &mut out, k)?;
                out.extend_from_slice(b" => ");
            }
            append_inspect(th, &mut out, v)?;
        }
        out.push(b'}');
        Ok(str_from_vec(out, inspect_encoding()))
    })
}
fn h_subset(th: &mut Thread, s: Value, o: Value, strict: bool) -> R {
    let o = expect_hash(th, o)?;
    let (n, m) = (hash_len(s), hash_len(o));
    if n > m || strict && n == m {
        return Ok(Value::FALSE);
    }
    for (k, v) in hash_pairs(s) {
        match hash_get(th, o, k)? {
            Some(w) if rb_eq(th, v, w)? => {}
            _ => return Ok(Value::FALSE),
        }
    }
    Ok(Value::TRUE)
}
fn key_simple(sym: Value) -> bool {
    let b = sym_bytes(sym);
    if b.is_empty() || !(b[0].is_ascii_alphabetic() || b[0] == b'_' || b[0] >= 0x80) {
        return false;
    }
    let enc = inspect_encoding();
    // Literal symbols from eval keep the original source bytes. A trail
    // byte that looks like punctuation is part of a multibyte character.
    if !b.is_ascii() && (sym_enc(sym).is_some_and(|e| e != enc) || !crate::string::enc_valid(b, enc)) {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c >= 0x80 {
            i += crate::string::enc_char_len(enc, b, i);
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            i += 1;
        } else {
            return i + 1 == b.len() && matches!(c, b'?' | b'!');
        }
    }
    true
}
fn h_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    hash_inspect(th, s)
}
fn h_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    hash_aref(th, s, a[0])
}
fn h_aset(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    hash_set(th, s, a[0], a[1])?;
    Ok(a[1])
}
fn h_fetch(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    if b.truthy() && a.len() > 1 {
        crate::kernel::warn_at_caller(th, "block supersedes default value argument", false)?;
    }
    if let Some(v) = hash_get(th, s, a[0])? {
        return Ok(v);
    }
    if b.truthy() {
        return yield1(th, b, a[0]);
    }
    if a.len() > 1 {
        return Ok(a[1]);
    }
    let ins = inspect_str(th, a[0])?;
    let e = exc_new(vm().c.key_error, &format!("key not found: {}", ins));
    ivar_set_raw(e, sym::IV_KEY, a[0]);
    ivar_set_raw(e, sym::IV_RECV, s);
    Err(raise_value(th, e))
}
fn h_key_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(hash_get(th, s, a[0])?.is_some()))
}
fn h_value_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for (_, v) in hash_pairs(s) {
        if rb_eq(th, v, a[0])? {
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}
fn h_key(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for (k, v) in hash_pairs(s) {
        if rb_eq(th, v, a[0])? {
            return Ok(k);
        }
    }
    Ok(Value::NIL)
}
fn h_delete(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    match hash_delete(th, s, a[0])? {
        Some(v) => Ok(v),
        None if b.truthy() => yield1(th, b, a[0]),
        None => Ok(Value::NIL),
    }
}
fn yield_pair(th: &mut Thread, b: Value, k: Value, v: Value) -> R {
    if is_proc(b) && rproc(b).lambda && proc_arity(b) == 2 {
        return yield_(th, b, &[k, v]);
    }
    // yj8 (CRuby rb_block_pair_yield_optimizable): a non-lambda Ruby block
    // needing more than one argument (|k, v|) gets k and v without the
    // [k, v] Array (it would be auto-splatted). JDRUBY_PAIR_YIELD=0: old.
    if pair_yield_ok(b) {
        return yield_(th, b, &[k, v]);
    }
    yield1(th, b, ary_new(vec![k, v]))
}
fn pair_yield_ok(b: Value) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_PAIR_YIELD").as_deref() != Ok("0")) || !is_proc(b) {
        return false;
    }
    let p = rproc(b);
    if p.lambda || p.meta.is_null() || p.native.is_some() {
        return false;
    }
    let ps = unsafe { &(*p.meta).params };
    ps.req + ps.post + (ps.kw_required > 0) as u32 > 1
}
fn h_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each", &[]);
    // compat12: CRuby each_pair_i yields one [k, v] to a lambda (arity 2 -> ArgumentError)
    if is_proc(b) && rproc(b).lambda && rproc(b).native.is_some() && typed::<crate::proc_::MethodObj>(rproc(b).extra).is_some() && proc_arity(b) == 2 && hash_len(s) > 0 {
        // a Method proc would splat the pair: report what the method call does in CRuby
        return Err(raise_argc(th, 1, 2, 2));
    }
    if is_proc(b) && rproc(b).lambda && rproc(b).native.is_none() && proc_arity(b) == 2 {
        hash_each(th, s, |th, k, v| yield1(th, b, ary_new(vec![k, v])).map(|_| ()))?;
        return Ok(s);
    }
    hash_each(th, s, |th, k, v| yield_pair(th, b, k, v).map(|_| ()))?;
    Ok(s)
}
fn h_each_key(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_key", &[]);
    hash_each(th, s, |th, k, _| yield1(th, b, k).map(|_| ()))?;
    Ok(s)
}
fn h_each_value(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_value", &[]);
    hash_each(th, s, |th, _, v| yield1(th, b, v).map(|_| ()))?;
    Ok(s)
}
fn h_keys(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(hash_pairs(s).into_iter().map(|p| p.0).collect()))
}
fn h_values(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(hash_pairs(s).into_iter().map(|p| p.1).collect()))
}
fn h_to_a(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    for (k, v) in hash_pairs(s) {
        ary_push(out, ary_new(vec![k, v]));
    }
    Ok(out)
}
fn h_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if !is_hash(o) {
        // rb_respond_to: respond_to_missing? counts (delegate_missing_to objects)
        let r = o.is_heap() && (respond_to(o, intern("to_hash"), false) || call_str(th, o, "respond_to?", &[intern("to_hash")])?.truthy());
        if r {
            return Ok(bool_v(call(th, o, sym::EQ, &[s])?.truthy()));
        }
        return Ok(Value::FALSE);
    }
    // compat12 (hash_equal): a compare_by_identity Hash never equals a normal one
    // (two empty ones are equal: hash_equal checks the size first)
    if hash_len(s) != hash_len(o) || hash_len(s) > 0 && rhash(s).h.cmp_id != rhash(o).h.cmp_id {
        return Ok(Value::FALSE);
    }
    crate::array::exec_recursive(s, o, 1, Value::TRUE, || {
        for (k, v) in hash_pairs(s) {
            match hash_get(th, o, k)? {
                Some(w) if rb_eq(th, v, w)? => {}
                _ => return Ok(Value::FALSE),
            }
        }
        Ok(Value::TRUE)
    })
}
fn h_eql(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if !is_hash(o) || hash_len(s) != hash_len(o) || hash_len(s) > 0 && rhash(s).h.cmp_id != rhash(o).h.cmp_id {
        return Ok(Value::FALSE);
    }
    crate::array::exec_recursive(s, o, 2, Value::TRUE, || {
        for (k, v) in hash_pairs(s) {
            match hash_get(th, o, k)? {
                Some(w) if call(th, v, intern("eql?"), &[w])?.truthy() => {}
                _ => return Ok(Value::FALSE),
            }
        }
        Ok(Value::TRUE)
    })
}
fn h_hash(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let h = recursive_hash(s, || {
        let mut h = hash_len(s) as u64;
        for (k, v) in hash_pairs(s) {
            h = h.wrapping_add(jdruby_runtime::fx::mix(key_hash(th, k, false)? ^ key_hash(th, v, false)?.rotate_left(17)));
        }
        Ok(h)
    })?;
    Ok(Value::fixnum((h >> 2) as i64))
}
fn h_merge_into(th: &mut Thread, dst: Value, srcs: &[Value], b: Value) -> R<()> {
    for &o in srcs {
        let o = match check_hash(th, o)? {
            Some(x) => x,
            None => return Err(raise_conv(th, o, "Hash")),
        };
        for (k, v) in hash_pairs(o) {
            let nv = if b.truthy() {
                match hash_get(th, dst, k)? {
                    Some(old) => yield_(th, b, &[k, old, v])?,
                    None => v,
                }
            } else {
                v
            };
            hash_set(th, dst, k, nv)?;
        }
    }
    Ok(())
}
fn dup_hash(s: Value) -> Value {
    dup_hash_extra(s, 0)
}
/// yj8: copy of `s` sized for `extra` more entries (merge: no regrowth into
/// a buffer after the copy; small results stay inline in the object).
fn dup_hash_extra(s: Value, extra: usize) -> Value {
    let h = hash_with_capacity(hash_len(s) + extra);
    hash_copy_into(h, s);
    rhash(h).h.default = rhash(s).h.default;
    rhash(h).h.default_proc = rhash(s).h.default_proc;
    wb(h, rhash(s).h.default);
    wb(h, rhash(s).h.default_proc);
    h
}
fn h_merge(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let extra: usize = a.iter().map(|&o| if is_hash(o) { hash_len(o) } else { 0 }).sum();
    let h = dup_hash_extra(s, extra);
    // compat12: rb_hash_dup keeps the receiver's class (subclass#merge -> subclass)
    let c = obj_class(s);
    if c != vm().c.hash {
        hdr(h).class = c;
    }
    h_merge_into(th, h, a, b)?;
    Ok(h)
}
fn h_update(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    modify(th, s)?;
    h_merge_into(th, s, a, b)?;
    Ok(s)
}
/// An empty Hash comparing like `s` (select/reject/transform_values keep
/// compare_by_identity, CRuby hash_dup_with_compare_by_id).
fn hash_like(s: Value) -> Value {
    let h = hash_new();
    rhash(h).h.cmp_id = rhash(s).h.cmp_id;
    h
}
fn filtered(th: &mut Thread, s: Value, b: Value, keep: bool) -> R {
    let h = hash_like(s);
    for (k, v) in hash_pairs(s) {
        if yield_pair2(th, b, k, v)?.truthy() == keep {
            hash_set(th, h, k, v)?;
        }
    }
    Ok(h)
}
fn yield_pair2(th: &mut Thread, b: Value, k: Value, v: Value) -> R {
    yield_(th, b, &[k, v])
}
fn h_select(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "select", &[]);
    filtered(th, s, b, true)
}
fn h_reject(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reject", &[]);
    filtered(th, s, b, false)
}
fn filter_bang(th: &mut Thread, s: Value, b: Value, keep: bool) -> R<bool> {
    modify(th, s)?;
    let mut changed = false;
    for (k, v) in hash_pairs(s) {
        if yield_pair2(th, b, k, v)?.truthy() != keep {
            hash_delete(th, s, k)?;
            changed = true;
        }
    }
    Ok(changed)
}
fn h_select_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "select!", &[]);
    Ok(if filter_bang(th, s, b, true)? { s } else { Value::NIL })
}
fn h_keep_if(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "keep_if", &[]);
    filter_bang(th, s, b, true)?;
    Ok(s)
}
fn h_reject_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reject!", &[]);
    Ok(if filter_bang(th, s, b, false)? { s } else { Value::NIL })
}
fn h_delete_if(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "delete_if", &[]);
    filter_bang(th, s, b, false)?;
    Ok(s)
}
fn h_map_hash(th: &mut Thread, s: Value, b: Value, keys: bool) -> R {
    let h = if keys { hash_new() } else { hash_like(s) };
    for (k, v) in hash_pairs(s) {
        if keys {
            let nk = yield1(th, b, k)?;
            hash_set(th, h, nk, v)?;
        } else {
            let nv = yield1(th, b, v)?;
            hash_set(th, h, k, nv)?;
        }
    }
    Ok(h)
}
fn h_transform_keys(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if let Some(&m) = a.first() {
        let m = expect_hash(th, m)?;
        let h = hash_new();
        for (k, v) in hash_pairs(s) {
            let nk = match hash_get(th, m, k)? {
                Some(x) => x,
                None if b.truthy() => yield1(th, b, k)?,
                None => k,
            };
            hash_set(th, h, nk, v)?;
        }
        return Ok(h);
    }
    need_block!(th, b, s, "transform_keys", &[]);
    h_map_hash(th, s, b, true)
}
/// CRuby rb_hash_transform_keys_bang: rewrites the receiver key by key, so a
/// `break` out of the block leaves the keys processed so far transformed.
fn h_transform_keys_bang(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let m = match a.first() {
        Some(&m) => Some(expect_hash(th, m)?),
        None if b.is_nil() => return enum_for(th, s, "transform_keys!", a),
        None => None,
    };
    modify(th, s)?;
    // flattened snapshot as a Ruby Array: keeps the pairs reachable once deleted from s
    let mut flat = Vec::new();
    for (k, v) in hash_pairs(s) { flat.push(k); flat.push(v); }
    let pairs = ary_new(flat);
    let new_keys = hash_new();
    let n = ary_ref(pairs).len() / 2;
    for i in 0..n {
        let (k, v) = { let p = ary_ref(pairs); (p[2 * i], p[2 * i + 1]) };
        let found = match m { Some(m) => hash_get(th, m, k)?, None => None };
        let nk = match found {
            Some(x) => x,
            None if b.truthy() => yield1(th, b, k)?,
            None => k,
        };
        if hash_get(th, new_keys, k)?.is_none() {
            hash_delete(th, s, k)?;
        }
        hash_set(th, s, nk, v)?;
        hash_set(th, new_keys, nk, Value::NIL)?;
    }
    Ok(s)
}
fn h_transform_values(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "transform_values", &[]);
    h_map_hash(th, s, b, false)
}
fn h_replace_with(th: &mut Thread, s: Value, n: Value) -> R {
    modify(th, s)?;
    if s == n {
        return Ok(s);
    }
    // CRuby rb_hash_replace copies the table (no rehash) and with it the source's
    // compare_by_identity ({}.compare_by_identity.replace({}) compares by eql? again)
    if is_hash(n) {
        // hash_copy_into clears `s` itself, keeping its buffers when they fit
        rhash(s).h.cmp_id = rhash(n).h.cmp_id;
        hash_copy_into(s, n);
        return Ok(s);
    }
    hash_clear(s);
    for (k, v) in hash_pairs(n) {
        hash_set(th, s, k, v)?;
    }
    Ok(s)
}
fn h_to_h(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Ok(if class_of(s) == vm().c.hash { s } else { dup_hash(s) });
    }
    let h = hash_new();
    for (k, v) in hash_pairs(s) {
        let p = yield_pair2(th, b, k, v)?;
        let Some(p) = check_ary(th, p)? else {
            return Err(th.type_error(format!("wrong element type {} (expected array)", class_name(obj_class(p)))));
        };
        if ary(p).len() != 2 {
            return Err(th.arg_error(format!("element has wrong array length (expected 2, was {})", ary(p).len())));
        }
        hash_set(th, h, ary(p)[0], ary(p)[1])?;
    }
    Ok(h)
}
fn h_slice(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let h = hash_new();
    rhash(h).h.cmp_id = rhash(s).h.cmp_id; // keeps compare_by_identity (empty hash: no rehash)
    for &k in a {
        if let Some(v) = hash_get(th, s, k)? {
            hash_set(th, h, k, v)?;
        }
    }
    Ok(h)
}
fn h_except(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let h = dup_hash(s);
    for &k in a {
        hash_delete(th, h, k)?;
    }
    rhash(h).h.default = Value::NIL;
    rhash(h).h.default_proc = Value::NIL;
    Ok(h)
}
fn h_values_at(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    for &k in a {
        let v = hash_aref(th, s, k)?;
        ary_push(out, v);
    }
    Ok(out)
}
fn h_fetch_values(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let out = ary_new(vec![]);
    for &k in a {
        let v = h_fetch(th, s, &[k], b)?;
        ary_push(out, v);
    }
    Ok(out)
}
fn h_invert(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let h = hash_new();
    for (k, v) in hash_pairs(s) {
        hash_set(th, h, v, k)?;
    }
    Ok(h)
}
fn h_shift(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    match hash_pairs(s).first().copied() {
        Some((k, v)) => {
            hash_delete(th, s, k)?;
            Ok(ary_new(vec![k, v]))
        }
        None => Ok(Value::NIL),
    }
}
fn h_compare_by_identity(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    rhash(s).h.cmp_id = true;
    hash_rehash(th, s)?;
    Ok(s)
}
fn h_default(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if let Some(&k) = a.first() {
        if rhash(s).h.default_proc.truthy() {
            let p = rhash(s).h.default_proc;
            return call_proc(th, p, &[s, k], Value::NIL);
        }
    }
    Ok(rhash(s).h.default)
}
fn h_find_all_any(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 0, 1)?;
    if !a.is_empty() {
        if b.truthy() {
            crate::kernel::warn_at_caller(th, "given block not used", false)?;
        }
        for (k, v) in hash_pairs(s) {
            if rb_eqq(th, a[0], ary_new(vec![k, v]))? {
                return Ok(Value::TRUE);
            }
        }
        return Ok(Value::FALSE);
    }
    if b.is_nil() {
        return Ok(bool_v(hash_len(s) > 0));
    }
    for (k, v) in hash_pairs(s) {
        if yield_pair(th, b, k, v)?.truthy() {
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}
fn h_dig(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    crate::array::dig(th, s, a)
}
/// Hash#count/#entries/#map are Enumerable's in CRuby: on a receiver whose `each` is
/// not Hash#each (user subclass override) they must go through that `each`.
fn each_overridden(s: Value) -> bool {
    let c = class_of(s);
    let hc = vm().c.hash;
    c != hc && find_method(c, intern("each")) != find_method(hc, intern("each"))
}
fn via_enumerable(th: &mut Thread, s: Value, name: &str, a: &[Value], b: Value) -> R {
    let m = find_method(vm().c.enumerable, intern(name)).unwrap();
    invoke(th, s, m, a, b, false)
}
fn h_entries(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if each_overridden(s) {
        return via_enumerable(th, s, "entries", a, b);
    }
    h_to_a(th, s, a, b)
}
fn h_sum_count(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.is_empty() && b.is_nil() && !each_overridden(s) {
        return Ok(usz(hash_len(s)));
    }
    let m = find_method(vm().c.enumerable, intern("count")).unwrap();
    invoke(th, s, m, a, b, false)
}
fn h_filter_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "filter_map", &[]);
    let out = ary_new(vec![]);
    for (k, v) in hash_pairs(s) {
        let r = yield_pair2(th, b, k, v)?;
        if r.truthy() {
            ary_push(out, r);
        }
    }
    Ok(out)
}
fn h_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "map", &[]);
    if each_overridden(s) {
        return via_enumerable(th, s, "map", _a, b);
    }
    let out = ary_new(vec![]);
    for (k, v) in hash_pairs(s) {
        let r = yield_pair(th, b, k, v)?;
        ary_push(out, r);
    }
    Ok(out)
}

pub fn init() {
    let c = &vm().c;
    let hc = c.hash;
    include_module(main_thread(), hc, c.enumerable).ok();
    cdata(hc).alloc = Some(h_alloc);
    def_private(hc, "initialize", -1, h_init);
    def_private(hc, "initialize_copy", 1, |th, s, a, _| { let o = a[0]; h_replace_with(th, s, o)?; hash_set_default(s, rhash(o).h.default); hash_set_default_proc(s, rhash(o).h.default_proc); Ok(s) });
    def_s(hc, "[]", -1, h_s_aref);
    // rb_check_convert_type: #to_hash returning neither nil nor a Hash is a TypeError
    def_s(hc, "try_convert", 1, |th, _, a, _| {
        let v = a[0];
        if is_hash(v) || !v.is_heap() {
            return Ok(if is_hash(v) { v } else { Value::NIL });
        }
        match call_opt(th, v, sym::TO_HASH, &[])? {
            Some(h) if is_hash(h) || h.is_nil() => Ok(h),
            Some(h) => {
                let (c, hc) = (class_name(obj_class(v)), class_name(obj_class(h)));
                Err(th.type_error(&format!("can't convert {c} to Hash ({c}#to_hash gives {hc})")))
            }
            None => Ok(Value::NIL),
        }
    });
    for (n, ar, f) in [
        ("inspect", 0, h_inspect as RFn),
        ("to_s", 0, h_inspect),
        ("[]", 1, h_aref),
        ("[]=", 2, h_aset),
        ("store", 2, h_aset),
        ("fetch", -1, h_fetch),
        ("key?", 1, h_key_p),
        ("has_key?", 1, h_key_p),
        ("include?", 1, h_key_p),
        ("member?", 1, h_key_p),
        ("value?", 1, h_value_p),
        ("has_value?", 1, h_value_p),
        ("key", 1, h_key),
        ("delete", 1, h_delete),
        ("each", 0, h_each),
        ("each_pair", 0, h_each),
        ("each_key", 0, h_each_key),
        ("each_value", 0, h_each_value),
        ("keys", 0, h_keys),
        ("values", 0, h_values),
        ("to_a", 0, h_to_a),
        ("entries", 0, h_entries),
        ("length", 0, |_, s, _, _| Ok(usz(hash_len(s)))),
        ("size", 0, |_, s, _, _| Ok(usz(hash_len(s)))),
        ("count", -1, h_sum_count),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(hash_len(s) == 0))),
        ("==", 1, h_eq),
        ("eql?", 1, h_eql),
        ("hash", 0, h_hash),
        ("merge", -1, h_merge),
        ("update", -1, h_update),
        ("merge!", -1, h_update),
        ("select", 0, h_select),
        ("filter", 0, h_select),
        ("reject", 0, h_reject),
        ("select!", 0, h_select_bang),
        ("filter!", 0, h_select_bang),
        ("keep_if", 0, h_keep_if),
        ("reject!", 0, h_reject_bang),
        ("delete_if", 0, h_delete_if),
        ("transform_keys", -1, h_transform_keys),
        ("transform_values", 0, h_transform_values),
        ("transform_keys!", -1, h_transform_keys_bang),
        ("transform_values!", 0, |th, s, _a, b| { need_block!(th, b, s, "transform_values!", &[]); modify(th, s)?; for (k, v) in hash_pairs(s) { let nv = yield1(th, b, v)?; hash_set(th, s, k, nv)?; } Ok(s) }),
        ("to_h", 0, h_to_h),
        ("to_hash", 0, |_, s, _, _| Ok(s)),
        ("to_proc", 0, |_, s, _, _| {
            // a lambda of one argument returning self[arg]
            fn hash_proc_call(th: &mut Thread, p: Value, args: &[Value], _b: Value) -> R {
                if args.len() != 1 {
                    return Err(raise_argc(th, args.len(), 1, 1));
                }
                let h = rproc(p).extra;
                call(th, h, intern("[]"), &[args[0]])
            }
            Ok(native_proc(hash_proc_call, s, 1, true))
        }),
        ("slice", -1, h_slice),
        ("except", -1, h_except),
        ("values_at", -1, h_values_at),
        ("fetch_values", -1, h_fetch_values),
        ("invert", 0, h_invert),
        ("<=", 1, |th, s, a, _| h_subset(th, s, a[0], false)),
        ("<", 1, |th, s, a, _| h_subset(th, s, a[0], true)),
        (">=", 1, |th, s, a, _| { let o = expect_hash(th, a[0])?; h_subset(th, o, s, false) }),
        (">", 1, |th, s, a, _| { let o = expect_hash(th, a[0])?; h_subset(th, o, s, true) }),
        ("shift", 0, h_shift),
        ("clear", 0, |th, s, _, _| { modify(th, s)?; hash_clear(s); Ok(s) }),
        ("replace", 1, |th, s, a, _| {
            let o = expect_hash(th, a[0])?;
            h_replace_with(th, s, o)?;
            // rb_hash_replace copies the argument's default / default_proc as well
            let (d, dp) = (rhash(o).h.default, rhash(o).h.default_proc);
            rhash(s).h.default = d;
            wb(s, d);
            rhash(s).h.default_proc = dp;
            wb(s, dp);
            Ok(s)
        }),
        ("compare_by_identity", 0, h_compare_by_identity),
        ("compare_by_identity?", 0, |_, s, _, _| Ok(bool_v(rhash(s).h.cmp_id))),
        ("default", -1, h_default),
        ("default=", 1, |th, s, a, _| { modify(th, s)?; rhash(s).h.default = a[0]; wb(s, a[0]); rhash(s).h.default_proc = Value::NIL; Ok(a[0]) }),
        ("default_proc", 0, |_, s, _, _| Ok(rhash(s).h.default_proc)),
        ("default_proc=", 1, |th, s, a, _| {
            modify(th, s)?;
            let mut p = a[0];
            if !p.is_nil() && !is_proc(p) {
                // rb_hash_set_default_proc: rb_check_convert_type(..., "to_proc")
                let c = if p.is_heap() { call_opt(th, p, intern("to_proc"), &[])? } else { None };
                match c {
                    Some(x) if is_proc(x) => p = x,
                    _ => return Err(th.type_error(format!("wrong default_proc type {} (expected Proc)", class_name(obj_class(a[0]))))),
                }
            }
            if is_proc(p) && rproc(p).lambda {
                let n = call_str(th, p, "arity", &[])?.as_fixnum();
                if n != 2 && (n >= 0 || n < -3) {
                    return Err(th.type_error(format!("default_proc takes two arguments (2 for {})", n)));
                }
            }
            rhash(s).h.default_proc = p;
            wb(s, p);
            rhash(s).h.default = Value::NIL;
            Ok(a[0])
        }),
        ("any?", -1, h_find_all_any),
        ("dig", -1, h_dig),
        ("filter_map", 0, h_filter_map),
        ("map", 0, h_map),
        ("collect", 0, h_map),
        ("rehash", 0, |th, s, _, _| { modify(th, s)?; hash_rehash(th, s)?; Ok(s) }),
        ("compact", 0, |th, s, _, _| {
            let h = hash_new();
            if rhash(s).h.cmp_id {
                h_compare_by_identity(th, h, &[], Value::NIL)?;
            }
            for (k, v) in hash_pairs(s) { if !v.is_nil() { hash_set(th, h, k, v)?; } }
            // rb_hash_compact keeps the default value / proc (hash_dup_with_compare_by_id)
            let (d, dp) = (rhash(s).h.default, rhash(s).h.default_proc);
            rhash(h).h.default = d;
            wb(h, d);
            rhash(h).h.default_proc = dp;
            wb(h, dp);
            Ok(h)
        }),
        ("compact!", 0, |th, s, _, _| { let n = hash_len(s); for (k, v) in hash_pairs(s) { if v.is_nil() { hash_delete(th, s, k)?; } } Ok(if hash_len(s) == n { Value::NIL } else { s }) }),
        ("first", -1, |th, s, a, _| { let p = hash_pairs(s); if a.is_empty() { return Ok(p.first().map_or(Value::NIL, |(k, v)| ary_new(vec![*k, *v]))); } let n = expect_int(th, a[0])? as usize; Ok(ary_new(p.iter().take(n).map(|(k, v)| ary_new(vec![*k, *v])).collect())) }),
        ("sort", 0, |th, s, a, b| { let arr = h_to_a(th, s, a, b)?; call_blk(th, arr, intern("sort"), &[], b) }),
        ("sum", -1, |th, s, a, b| { let arr = h_to_a(th, s, &[], Value::NIL)?; call_blk(th, arr, intern("sum"), a, b) }),
        ("flatten", -1, |th, s, a, _| { let pairs = ary_new(vec![]); for (k, v) in hash_pairs(s) { ary_push(pairs, k); ary_push(pairs, v); } let d = if a.is_empty() { 1 } else { expect_int(th, a[0])? }; if d - 1 > 0 { return call_str(th, pairs, "flatten", &[Value::fixnum(d - 1)]); } if d < 0 { return call_str(th, pairs, "flatten", &[]); } Ok(pairs) }),
        ("rassoc", 1, |th, s, a, _| { for (k, v) in hash_pairs(s) { if rb_eq(th, v, a[0])? { return Ok(ary_new(vec![k, v])); } } Ok(Value::NIL) }),
        // compat11: the first pair whose key == the argument (CRuby rb_hash_assoc), stored key
        ("assoc", 1, |th, s, a, _| {
            for (k, v) in hash_pairs(s) {
                let eq = k == a[0] || rb_eq(th, k, a[0])?;
                if eq {
                    return Ok(ary_new(vec![k, v]));
                }
            }
            Ok(Value::NIL)
        }),
        ("deconstruct_keys", 1, |_, s, _, _| Ok(s)),
    ] {
        def(hc, n, ar, f);
    }
}
fn expect_hash(th: &mut Thread, v: Value) -> R {
    match check_hash(th, v)? {
        Some(h) => Ok(h),
        None => Err(raise_conv(th, v, "Hash")),
    }
}
