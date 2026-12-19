//! Enumerable (generic over `each`).
use crate::util::*;
use jdruby_runtime::*;

/// Iterates `s.each`, packing multiple yielded values into one Array.
pub fn each_val(th: &mut Thread, s: Value, f: &mut dyn FnMut(&mut Thread, Value) -> R<()>) -> R {
    iterate(th, s, sym::EACH, &[], &mut |th, args| {
        f(th, pack_args(args))?;
        Ok(Value::NIL)
    })
}
pub fn to_vec(th: &mut Thread, s: Value) -> R<Vec<Value>> {
    if is_array(s) {
        return Ok(ary(s).clone());
    }
    let out = ary_new(vec![]);
    each_val(th, s, &mut |_, v| {
        ary_push(out, v);
        Ok(())
    })?;
    Ok(ary(out).clone())
}
fn e_to_a(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    iterate(th, s, sym::EACH, a, &mut |_, args| {
        ary_push(out, pack_args(args));
        Ok(Value::NIL)
    })?;
    Ok(out)
}
fn yv(th: &mut Thread, b: Value, v: Value) -> R {
    yield1(th, b, v)
}
fn e_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "map", &[]);
    let out = ary_new(vec![]);
    with_block(th, &mut |th, args| {
        let r = yield_(th, b, args)?;
        ary_push(out, r);
        Ok(Value::NIL)
    }, |th, proc| {
        rproc(proc).arity = proc_arity(b);
        call_blk(th, s, sym::EACH, &[], proc)
    })?;
    Ok(out)
}
fn e_flat_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "flat_map", &[]);
    let out = ary_new(vec![]);
    iterate(th, s, sym::EACH, &[], &mut |th, args| {
        let r = yield_(th, b, args)?;
        match check_ary(th, r)? {
            Some(x) => {
                for e in ary(x).clone() {
                    ary_push(out, e);
                }
            }
            None => ary_push(out, r),
        }
        Ok(Value::NIL)
    })?;
    Ok(out)
}
fn select_impl(th: &mut Thread, s: Value, b: Value, keep: bool) -> R {
    let out = ary_new(vec![]);
    each_val(th, s, &mut |th, v| {
        if yv(th, b, v)?.truthy() == keep {
            ary_push(out, v);
        }
        Ok(())
    })?;
    Ok(out)
}
fn e_select(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "select", &[]);
    select_impl(th, s, b, true)
}
fn e_reject(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reject", &[]);
    select_impl(th, s, b, false)
}
fn e_filter_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "filter_map", &[]);
    let out = ary_new(vec![]);
    each_val(th, s, &mut |th, v| {
        let r = yv(th, b, v)?;
        if r.truthy() {
            ary_push(out, r);
        }
        Ok(())
    })?;
    Ok(out)
}
fn e_find(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "find", a);
    let mut hit = false;
    let r = each_val(th, s, &mut |th, v| {
        if yv(th, b, v)?.truthy() {
            hit = true;
            Err(iter_break(th, v))
        } else {
            Ok(())
        }
    })?;
    if !hit {
        return Ok(if !a.is_empty() && !a[0].is_nil() { call(th, a[0], sym::CALL, &[])? } else { Value::NIL });
    }
    Ok(r)
}
fn e_find_index(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    if a.is_empty() && b.is_nil() {
        return enum_for(th, s, "find_index", a);
    }
    let mut i = 0i64;
    let r = iterate(th, s, sym::EACH, &[], &mut |th, args| {
        let hit = if a.is_empty() { yield_(th, b, args)?.truthy() } else { let v = pack_args(args); rb_eq(th, v, a[0])? };
        if hit {
            return Err(iter_break(th, fix(i)));
        }
        i += 1;
        Ok(Value::NIL)
    })?;
    Ok(if r.is_fixnum() && r == fix(i) && i >= 0 { r } else { Value::NIL })
}
fn e_each_with_index(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_with_index", a);
    let mut i = 0;
    iterate(th, s, sym::EACH, a, &mut |th, args| {
        yield_(th, b, &[pack_args(args), fix(i)])?;
        i += 1;
        Ok(Value::NIL)
    })?;
    Ok(s)
}
fn e_each_with_object(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_with_object", a);
    let memo = a[0];
    each_val(th, s, &mut |th, v| yield_(th, b, &[v, memo]).map(|_| ()))?;
    Ok(memo)
}
fn e_inject(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.is_empty() && b.is_nil() {
        return Err(raise_argc(th, 0, 1, 2));
    }
    if a.len() >= 2 && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", true)?;
    }
    let (mut acc, op) = match (a.len(), b.truthy()) {
        (0, _) => (Value::UNDEF, None),
        (1, true) => (a[0], None),
        (1, false) => (Value::UNDEF, Some(expect_sym(th, a[0])?)),
        _ => (a[0], Some(expect_sym(th, a[1])?)),
    };
    // ax1: an Array whose #each is the builtin walks its elements here (no
    // each dispatch, no native block per element). JDRUBY_ARRAY_INJECT=0: old.
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if is_array(s)
        && *ON.get_or_init(|| !std::env::var("JDRUBY_ARRAY_INJECT").is_ok_and(|v| v == "0"))
        && find_method(class_of(s), sym::EACH).is_some_and(|m| rme(m).owner == vm().c.array && rme(m).kind == MeKind::Builtin)
    {
        let mut i = 0;
        while let Some(v) = ary_get(s, i) {
            acc = if acc.is_undef() {
                v
            } else if let Some(op) = op {
                if op == sym::PLUS && acc.is_fixnum() && v.is_fixnum() {
                    int_from_i128(acc.as_fixnum() as i128 + v.as_fixnum() as i128)
                } else {
                    call(th, acc, op, &[v])?
                }
            } else {
                yield_(th, b, &[acc, v])?
            };
            i += 1;
        }
        return Ok(if acc.is_undef() { Value::NIL } else { acc });
    }
    each_val(th, s, &mut |th, v| {
        acc = if acc.is_undef() {
            v
        } else if let Some(op) = op {
            if op == sym::PLUS && acc.is_fixnum() && v.is_fixnum() {
                int_from_i128(acc.as_fixnum() as i128 + v.as_fixnum() as i128)
            } else {
                call(th, acc, op, &[v])?
            }
        } else {
            yield_(th, b, &[acc, v])?
        };
        Ok(())
    })?;
    Ok(if acc.is_undef() { Value::NIL } else { acc })
}
fn e_sum(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let v = to_vec(th, s)?;
    let arr = ary_new(v);
    call_blk(th, arr, intern("sum"), a, b)
}
fn e_count(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 0, 1)?;
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    let mut n = 0;
    iterate(th, s, sym::EACH, &[], &mut |th, args| {
        let hit = if !a.is_empty() { rb_eq(th, pack_args(args), a[0])? } else if b.truthy() { yield_(th, b, args)?.truthy() } else { true };
        if hit {
            n += 1;
        }
        Ok(Value::NIL)
    })?;
    Ok(fix(n))
}
fn minmax_impl(th: &mut Thread, s: Value, a: &[Value], b: Value, want_max: bool, by: bool) -> R {
    let n = if a.is_empty() || a[0].is_nil() { None } else {
        let k = expect_int(th, a[0])?;
        if k < 0 {
            return Err(th.arg_error(format!("negative size ({k})")));
        }
        Some(k as usize)
    };
    let vals = to_vec(th, s)?;
    let mut keyed: Vec<(Value, Value)> = Vec::new();
    // block results (allocated by compiled code, not on the temps net) are
    // kept only in `keyed`, a Rust Vec: hold them in a GC Array (rt11 audit)
    let _g = root_scope();
    let hold = root(ary_new(vec![]));
    for v in vals {
        let k = if by { yv(th, b, v)? } else { v };
        if by {
            ary_push(hold, k);
        }
        keyed.push((k, v));
    }
    let mut cmp = |th: &mut Thread, x: Value, y: Value| -> R<std::cmp::Ordering> {
        if !by && b.truthy() {
            let r = yield_(th, b, &[x, y])?;
            Ok(cmp_to_i(th, r, x, y)?.cmp(&0))
        } else {
            compare(th, x, y)
        }
    };
    match n {
        None => {
            let mut best: Option<(Value, Value)> = None;
            for (k, v) in keyed {
                best = match best {
                    None => Some((k, v)),
                    Some((bk, bv)) => {
                        let o = cmp(th, k, bk)?;
                        if want_max && o.is_gt() || !want_max && o.is_lt() { Some((k, v)) } else { Some((bk, bv)) }
                    }
                };
            }
            Ok(best.map_or(Value::NIL, |x| x.1))
        }
        Some(n) => {
            let mut ks: Vec<Value> = keyed.iter().map(|x| x.0).collect();
            let mut idx: Vec<usize> = (0..ks.len()).collect();
            let mut ivals: Vec<Value> = idx.iter().map(|&i| Value::fixnum(i as i64)).collect();
            let kc = ks.clone();
            sort_by_fn(th, &mut ivals, &mut |th, x, y| {
                let o = cmp(th, kc[x.as_fixnum() as usize], kc[y.as_fixnum() as usize])?;
                Ok(if want_max { o.reverse() } else { o })
            })?;
            idx = ivals.iter().map(|x| x.as_fixnum() as usize).collect();
            ks.clear();
            Ok(ary_new(idx.into_iter().take(n).map(|i| keyed[i].1).collect()))
        }
    }
}
pub fn sort_by_vec(th: &mut Thread, s: Value, b: Value) -> R<Vec<Value>> {
    // Compute the key during each, so a block mutating the collection can
    // affect the remaining elements. Keep both keys and original values alive.
    let vals = ary_new(vec![]);
    let keys = ary_new(vec![]);
    each_val(th, s, &mut |th, v| {
        let k = yv(th, b, v)?;
        ary_push(vals, v);
        ary_push(keys, k);
        Ok(())
    })?;
    let mut idx: Vec<Value> = (0..ary_ref(vals).len()).map(|i| Value::fixnum(i as i64)).collect();
    sort_by_fn(th, &mut idx, &mut |th, x, y| compare(th, ary_ref(keys)[x.as_fixnum() as usize], ary_ref(keys)[y.as_fixnum() as usize]))?;
    Ok(idx.into_iter().map(|i| ary_ref(vals)[i.as_fixnum() as usize]).collect())
}
fn e_sort_by(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "sort_by", &[]);
    Ok(ary_new(sort_by_vec(th, s, b)?))
}
fn e_sort(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let mut v = to_vec(th, s)?;
    crate::array::sort_values(th, &mut v, b)?;
    Ok(ary_new(v))
}
fn e_group_by(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "group_by", &[]);
    let h = hash_new();
    each_val(th, s, &mut |th, v| {
        let k = yv(th, b, v)?;
        match hash_get(th, h, k)? {
            Some(a) => ary_push(a, v),
            None => hash_set(th, h, k, ary_new(vec![v]))?,
        }
        Ok(())
    })?;
    Ok(h)
}
fn e_partition(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "partition", &[]);
    let (t, f) = (ary_new(vec![]), ary_new(vec![]));
    each_val(th, s, &mut |th, v| {
        ary_push(if yv(th, b, v)?.truthy() { t } else { f }, v);
        Ok(())
    })?;
    Ok(ary_new(vec![t, f]))
}
fn e_tally(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.len() > 1 {
        return Err(raise_argc(th, a.len(), 0, 1));
    }
    // tally(hash) accumulates into the given (unfrozen) hash
    let h = match a.first() {
        Some(&x) => {
            let h = crate::util::expect_hash(th, x)?;
            check_frozen(th, h)?;
            h
        }
        None => hash_new(),
    };
    each_val(th, s, &mut |th, v| {
        let c = hash_get(th, h, v)?.unwrap_or(Value::fixnum(0));
        if !is_integer(c) {
            return Err(th.type_error(format!("wrong argument type {} (expected Integer)", class_name(obj_class(c)))));
        }
        let n = int_binop(th, IntOp::Add, c, Value::fixnum(1))?;
        hash_set(th, h, v, n)
    })?;
    Ok(h)
}
fn e_include(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let r = each_val(th, s, &mut |th, v| if rb_eq(th, v, a[0])? { Err(iter_break(th, Value::TRUE)) } else { Ok(()) })?;
    Ok(bool_v(r == Value::TRUE))
}
fn e_first(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        let r = each_val(th, s, &mut |th, v| Err(iter_break(th, ary_new(vec![v]))))?;
        return Ok(if is_array(r) && r != s && ary(r).len() == 1 { ary(r)[0] } else { Value::NIL });
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("attempt to take negative size"));
    }
    let out = ary_new(vec![]);
    if n == 0 {
        return Ok(out);
    }
    each_val(th, s, &mut |th, v| {
        ary_push(out, v);
        if ary(out).len() as i64 >= n {
            return Err(iter_break(th, Value::NIL));
        }
        Ok(())
    })?;
    Ok(out)
}
fn e_take_while(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "take_while", &[]);
    let out = ary_new(vec![]);
    iterate(th, s, sym::EACH, &[], &mut |th, args| {
        if !yield_(th, b, args)?.truthy() {
            return Err(iter_break(th, Value::NIL));
        }
        ary_push(out, pack_args(args));
        Ok(Value::NIL)
    })?;
    Ok(out)
}
fn e_drop(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("attempt to drop negative size"));
    }
    let v = to_vec(th, s)?;
    Ok(ary_new(v.into_iter().skip(n as usize).collect()))
}
fn e_drop_while(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "drop_while", &[]);
    let out = ary_new(vec![]);
    let mut dropping = true;
    each_val(th, s, &mut |th, v| {
        if dropping && yv(th, b, v)?.truthy() {
            return Ok(());
        }
        dropping = false;
        ary_push(out, v);
        Ok(())
    })?;
    Ok(out)
}
fn pred(th: &mut Thread, s: Value, a: &[Value], b: Value, mode: u8) -> R {
    // mode: 0 any, 1 all, 2 none, 3 one
    check_args(th, a, 0, 1)?;
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    let mut count = 0;
    // cg27: an Array walks its elements directly, as CRuby's Array#any?/
    // all?/none?/one? do (they ignore an overridden #each): no native block,
    // no each dispatch, no break-by-throw (Rails ~650k calls per server run).
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if is_array(s) && *ON.get_or_init(|| !std::env::var("JDRUBY_ARRAY_PRED").is_ok_and(|v| v == "0")) {
        let mut i = 0;
        while i < ary(s).len() {
            let v = ary(s)[i];
            let t = if !a.is_empty() { rb_eqq(th, a[0], v)? } else if b.truthy() { yield_(th, b, &[v])?.truthy() } else { v.truthy() };
            match mode {
                0 if t => return Ok(Value::TRUE),
                1 if !t => return Ok(Value::FALSE),
                2 if t => return Ok(Value::FALSE),
                3 if t => {
                    count += 1;
                    if count > 1 {
                        return Ok(Value::FALSE);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        return Ok(match mode {
            0 => Value::FALSE,
            1 | 2 => Value::TRUE,
            _ => bool_v(count == 1),
        });
    }
    // the block gets the values #each yielded (several when it yields several)
    let r = iterate(th, s, sym::EACH, &[], &mut |th, args| {
        let t = if !a.is_empty() { let v = pack_args(args); rb_eqq(th, a[0], v)? } else if b.truthy() { yield_(th, b, args)?.truthy() } else { pack_args(args).truthy() };
        match mode {
            0 if t => return Err(iter_break(th, Value::TRUE)),
            1 if !t => return Err(iter_break(th, Value::FALSE)),
            2 if t => return Err(iter_break(th, Value::FALSE)),
            3 if t => {
                count += 1;
                if count > 1 {
                    return Err(iter_break(th, Value::FALSE));
                }
            }
            _ => {}
        }
        Ok(Value::NIL)
    })?;
    if r == Value::TRUE || r == Value::FALSE {
        return Ok(r);
    }
    Ok(match mode {
        0 => Value::FALSE,
        1 | 2 => Value::TRUE,
        _ => bool_v(count == 1),
    })
}
fn e_each_slice(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n <= 0 {
        return Err(th.arg_error("invalid slice size"));
    }
    need_block!(th, b, s, "each_slice", a);
    let mut cur = ary_new(vec![]);
    each_val(th, s, &mut |th, v| {
        ary_push(cur, v);
        if ary(cur).len() as i64 == n {
            let c = std::mem::replace(&mut cur, ary_new(vec![]));
            yield1(th, b, c)?;
        }
        Ok(())
    })?;
    if !ary(cur).is_empty() {
        yield1(th, b, cur)?;
    }
    Ok(s)
}
fn e_each_cons(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n <= 0 {
        return Err(th.arg_error("invalid size"));
    }
    need_block!(th, b, s, "each_cons", a);
    // the window lives in a GC Array: yielded values may be fresh objects of
    // compiled code that nothing else holds (rt11 rooting audit)
    let _g = root_scope();
    let win = root(ary_new(vec![]));
    each_val(th, s, &mut |th, v| {
        ary_push(win, v);
        if ary(win).len() as i64 > n {
            ary(win).remove(0);
        }
        if ary(win).len() as i64 == n {
            let snap = ary(win).clone();
            yield1(th, b, ary_new(snap))?;
        }
        Ok(())
    })?;
    Ok(s)
}
fn e_zip(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let v = to_vec(th, s)?;
    let arr = ary_new(v);
    let _g = root_scope();
    root(arr);
    // enum_zip: all to_ary-convertible -> Arrays; otherwise every argument must
    // respond to #each and is read through to_enum(:each)
    let mut others = Vec::new();
    let mut allary = true;
    for &o in a {
        match check_ary(th, o)? {
            Some(x) => others.push(root(x)),
            None => {
                allary = false;
                break;
            }
        }
    }
    if !allary {
        others.clear();
        let n = Value::fixnum(ary_ref(arr).len() as i64);
        for &o in a {
            if !call_str(th, o, "respond_to?", &[sym::EACH])?.truthy() {
                return Err(th.type_error(format!("wrong argument type {} (must respond to :each)", class_name(obj_class(o)))));
            }
            let en = call_str(th, o, "to_enum", &[sym::EACH])?;
            let x = call_str(th, en, "take", &[n])?;
            others.push(root(x));
        }
    }
    call_blk(th, arr, intern("zip"), &others, b)
}
fn e_compact(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    each_val(th, s, &mut |_, v| {
        if !v.is_nil() {
            ary_push(out, v);
        }
        Ok(())
    })?;
    Ok(out)
}
fn e_uniq(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let v = to_vec(th, s)?;
    call_blk(th, ary_new(v), intern("uniq"), &[], b)
}
/// enum.c enum_to_h: arguments go to #each; each element (or block result) must be a pair
fn e_to_h(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let h = hash_new();
    let _g = root_scope();
    root(h);
    iterate(th, s, sym::EACH, a, &mut |th, args| {
        let v = pack_args(args);
        let p = if b.truthy() { yield1(th, b, v)? } else { v };
        let Some(pr) = check_ary(th, p)? else {
            let cn = match p { Value::NIL => "nil".to_string(), Value::TRUE => "true".to_string(), Value::FALSE => "false".to_string(), _ => class_name(obj_class(p)) };
            return Err(th.type_error(format!("wrong element type {cn} (expected array)")));
        };
        if ary_ref(pr).len() != 2 {
            return Err(th.arg_error(format!("element has wrong array length (expected 2, was {})", ary_ref(pr).len())));
        }
        let (k, v) = (ary_ref(pr)[0], ary_ref(pr)[1]);
        hash_set(th, h, k, v)?;
        Ok(Value::NIL)
    })?;
    Ok(h)
}
/// Argument checks of slice_before/slice_after (pattern xor block) and chunk_while/slice_when/chunk
/// (block), then the streaming Enumerator (crate::enumerator::make_slicer).
pub fn slicer_for(th: &mut Thread, s: Value, a: &[Value], b: Value, kind: i64) -> R {
    match kind {
        0 | 1 => {
            if b.is_nil() {
                if a.len() != 1 {
                    return Err(raise_argc(th, a.len(), 1, 1));
                }
            } else if !a.is_empty() {
                return Err(raise_argc(th, a.len(), 0, 0));
            }
        }
        _ => {
            if !a.is_empty() {
                return Err(raise_argc(th, a.len(), 0, 0));
            }
            if b.is_nil() {
                if kind == 4 {
                    return crate::enumerator::make_enum(th, s, intern("chunk"), vec![], Value::NIL);
                }
                return Err(th.arg_error("tried to create Proc object without a block"));
            }
        }
    }
    let pat = if (kind == 0 || kind == 1) && b.is_nil() { a[0] } else { Value::UNDEF };
    crate::enumerator::make_slicer(th, s, kind, pat, b)
}
fn e_minmax(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    // one pass over #each (enum_minmax), then min and max of the collected elements
    let s = if is_array(s) { s } else { let v = to_vec(th, s)?; ary_new(v) };
    let _g = root_scope();
    root(s);
    let lo = minmax_impl(th, s, &[], b, false, false)?;
    let hi = minmax_impl(th, s, &[], b, true, false)?;
    Ok(ary_new(vec![lo, hi]))
}
fn e_cycle(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // CRuby enum_cycle: arity 0..1; n <= 0 does nothing; the first pass yields as
    // #each goes (saving the elements), later passes replay the saved ones
    check_args(th, a, 0, 1)?;
    need_block!(th, b, s, "cycle", a);
    let n = match a.first() {
        Some(&v) if !v.is_nil() => {
            let n = expect_int(th, v)?;
            if n <= 0 {
                return Ok(Value::NIL);
            }
            Some(n)
        }
        _ => None,
    };
    let saved = ary_new(vec![]);
    let _g = root_scope();
    root(saved);
    iterate(th, s, sym::EACH, &[], &mut |th, args| {
        let v = pack_args(args);
        ary_push(saved, v);
        yield_(th, b, args)
    })?;
    if ary_ref(saved).is_empty() {
        return Ok(Value::NIL);
    }
    let mut left = n.map(|n| n - 1);
    while left.is_none_or(|l| l > 0) {
        let items = ary(saved).clone();
        for v in items {
            yield1(th, b, v)?;
        }
        left = left.map(|l| l - 1);
    }
    Ok(Value::NIL)
}
fn e_reverse_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reverse_each", &[]);
    let v = to_vec(th, s)?;
    for x in v.into_iter().rev() {
        yield1(th, b, x)?;
    }
    Ok(s)
}
fn e_grep(th: &mut Thread, s: Value, a: &[Value], b: Value, keep: bool) -> R {
    let out = ary_new(vec![]);
    let pat = a[0];
    // without a block a Regexp pattern matches with match? semantics: $~ is left alone
    let keep_md = b.is_nil() && crate::regexp::is_regexp(pat);
    let saved = if keep_md { last_match(th) } else { Value::NIL };
    let _g = root_scope();
    root(saved);
    root(out);
    each_val(th, s, &mut |th, v| {
        if rb_eqq(th, pat, v)? == keep {
            let r = if b.truthy() { yv(th, b, v)? } else { v };
            ary_push(out, r);
        }
        Ok(())
    })?;
    if keep_md {
        set_last_match(th, saved);
    }
    Ok(out)
}
fn e_each_entry(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_entry", a);
    // compat12: extra arguments go to #each (enum_each_entry)
    iterate(th, s, sym::EACH, a, &mut |th, args| {
        yv(th, b, pack_args(args))?;
        Ok(Value::NIL)
    })?;
    Ok(s)
}

pub fn init() {
    let e = vm().c.enumerable;
    for (n, ar, f) in [
        ("to_a", -1, e_to_a as RFn),
        ("entries", -1, e_to_a),
        ("map", 0, e_map),
        ("collect", 0, e_map),
        ("flat_map", 0, e_flat_map),
        ("collect_concat", 0, e_flat_map),
        ("select", 0, e_select),
        ("filter", 0, e_select),
        ("reject", 0, e_reject),
        ("filter_map", 0, e_filter_map),
        ("compact", 0, e_compact),
        ("find", -1, e_find),
        ("detect", -1, e_find),
        ("find_index", -1, e_find_index),
        ("find_all", 0, e_select),
        ("each_with_index", -1, e_each_with_index),
        ("each_with_object", 1, e_each_with_object),
        ("inject", -1, e_inject),
        ("reduce", -1, e_inject),
        ("sum", -1, e_sum),
        ("count", -1, e_count),
        ("min", -1, |th, s, a, b| minmax_impl(th, s, a, b, false, false)),
        ("max", -1, |th, s, a, b| minmax_impl(th, s, a, b, true, false)),
        ("min_by", -1, |th, s, a, b| { need_block!(th, b, s, "min_by", a); minmax_impl(th, s, a, b, false, true) }),
        ("max_by", -1, |th, s, a, b| { need_block!(th, b, s, "max_by", a); minmax_impl(th, s, a, b, true, true) }),
        ("minmax", 0, e_minmax),
        ("minmax_by", 0, |th, s, a, b| { need_block!(th, b, s, "minmax_by", a); let lo = call_blk(th, s, intern("min_by"), &[], b)?; let hi = call_blk(th, s, intern("max_by"), &[], b)?; Ok(ary_new(vec![lo, hi])) }),
        ("sort", 0, e_sort),
        ("sort_by", 0, e_sort_by),
        ("group_by", 0, e_group_by),
        ("partition", 0, e_partition),
        ("tally", -1, e_tally),
        ("include?", 1, e_include),
        ("member?", 1, e_include),
        ("first", -1, e_first),
        ("take", 1, e_first),
        ("take_while", 0, e_take_while),
        ("drop", 1, e_drop),
        ("drop_while", 0, e_drop_while),
        ("any?", -1, |th, s, a, b| pred(th, s, a, b, 0)),
        ("all?", -1, |th, s, a, b| pred(th, s, a, b, 1)),
        ("none?", -1, |th, s, a, b| pred(th, s, a, b, 2)),
        ("one?", -1, |th, s, a, b| pred(th, s, a, b, 3)),
        ("each_slice", 1, e_each_slice),
        ("each_cons", 1, e_each_cons),
        ("zip", -1, e_zip),
        ("uniq", 0, e_uniq),
        ("to_h", -1, e_to_h),
        ("slice_before", -1, |th, s, a, b| slicer_for(th, s, a, b, 0)),
        ("slice_after", -1, |th, s, a, b| slicer_for(th, s, a, b, 1)),
        ("chunk_while", -1, |th, s, a, b| slicer_for(th, s, a, b, 2)),
        ("slice_when", -1, |th, s, a, b| slicer_for(th, s, a, b, 3)),
        ("chunk", -1, |th, s, a, b| slicer_for(th, s, a, b, 4)),
        ("grep", 1, |th, s, a, b| e_grep(th, s, a, b, true)),
        ("grep_v", 1, |th, s, a, b| e_grep(th, s, a, b, false)),
        ("cycle", -1, e_cycle),
        ("reverse_each", 0, e_reverse_each),
        ("each_entry", -1, e_each_entry),
        ("lazy", 0, |th, s, _, _| crate::enumerator::make_lazy(th, s)),
        // compat11: to_set(klass = Set, *args, &block) = klass.new(self, *args, &block)
        ("to_set", -1, |th, s, a, b| {
            if a.is_empty() && b.is_nil() {
                let v = to_vec(th, s)?;
                return crate::misc::set_from(th, &v);
            }
            if !a.is_empty() {
                crate::kernel::warn_at_caller(th, "passing arguments to Enumerable#to_set is deprecated", false)?;
            }
            let k = match a.first() { Some(&k) => k, None => jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("Set"), false)? };
            let mut args = vec![s];
            if a.len() > 1 {
                args.extend_from_slice(&a[1..]);
            }
            call_blk(th, k, sym::NEW, &args, b)
        }),
    ] {
        def(e, n, ar, f);
    }
}
