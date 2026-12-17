//! Range.
use crate::util::*;
use jdruby_runtime::*;

fn rr(v: Value) -> &'static mut RRange {
    rrange(v)
}
fn r_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    if c == vm().c.range {
        check_args(th, a, 2, 3)?;
        let r = unsafe { jd_rt_range_new(th.head_ptr(), a[0], a[1], arg(a, 2).truthy() as u64) };
        return chk(r);
    }
    // a subclass: allocate + (possibly overridden) #initialize
    let o = r_alloc(th, c)?;
    let _g = root_scope();
    root(o);
    call_blk(th, o, sym::INITIALIZE, a, b)?;
    Ok(o)
}
fn r_alloc(_th: &mut Thread, c: Value) -> R {
    let o = range_new(Value::NIL, Value::NIL, false);
    hdr(o).class = c;
    wb(o, c);
    jdruby_gc::fl_clear(o, FL_FROZEN);
    Ok(o)
}
/// Range#initialize (private): only on an allocated, not yet initialized Range.
fn r_initialize(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    check_frozen(th, s)?;
    let r = chk(unsafe { jd_rt_range_new(th.head_ptr(), a[0], a[1], arg(a, 2).truthy() as u64) })?;
    let (x, y) = (rr(r), rr(s));
    y.beg = x.beg;
    y.end = x.end;
    y.excl = x.excl;
    wb(s, x.beg);
    wb(s, x.end);
    if class_of(s) == vm().c.range {
        jdruby_gc::fl_set(s, FL_FROZEN);
    }
    Ok(Value::NIL)
}
fn r_inspect_impl(th: &mut Thread, s: Value, insp: bool) -> R {
    let r = rr(s);
    let (b, e, x) = (r.beg, r.end, r.excl);
    let f = |th: &mut Thread, v: Value| -> R<String> { if insp { inspect_str(th, v) } else { to_s_string(th, v) } };
    // compat11: nil..nil shows both ends
    let both = b.is_nil() && e.is_nil();
    let bs = if b.is_nil() && insp && !both { String::new() } else { f(th, b)? };
    let es = if e.is_nil() && insp && !both { String::new() } else { f(th, e)? };
    Ok(str_from(format!("{}{}{}", bs, if x { "..." } else { ".." }, es)))
}
fn r_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each", &[]);
    let r = rr(s);
    let (beg, end, excl) = (r.beg, r.end, r.excl);
    if beg.is_fixnum() && (end.is_fixnum() || end.is_nil()) {
        let mut i = beg.as_fixnum();
        let e = if end.is_nil() { i64::MAX } else { end.as_fixnum() - excl as i64 };
        while i <= e {
            yield1(th, b, Value::fixnum(i))?;
            i += 1;
        }
        return Ok(s);
    }
    if is_integer(beg) && (is_integer(end) || end.is_nil()) {
        let mut i = beg;
        loop {
            if !end.is_nil() {
                let c = int_cmp(i, end);
                if c.is_gt() || excl && c.is_eq() {
                    break;
                }
            }
            yield1(th, b, i)?;
            i = int_binop(th, IntOp::Add, i, Value::fixnum(1))?;
        }
        return Ok(s);
    }
    if is_float(beg) {
        return Err(th.type_error("can't iterate from Float"));
    }
    if beg.is_nil() {
        return Err(th.type_error("can't iterate from NilClass"));
    }
    if is_string(beg) && is_string(end) {
        return call_blk(th, beg, intern("upto"), &[end, bool_v(excl)], b);
    }
    if is_symbol(beg) && is_symbol(end) {
        // Symbol ranges iterate like the String range of their names, yielding Symbols
        let (bs, es) = (str_from(sym_str(beg).to_string()), str_from(sym_str(end).to_string()));
        iterate(th, bs, intern("upto"), &[es, bool_v(excl)], &mut |th, args| {
            let x = intern(&str_lossy(args[0]));
            yield1(th, b, x)
        })?;
        return Ok(s);
    }
    if !respond_to(beg, sym::SUCC, false) {
        return Err(th.type_error(format!("can't iterate from {}", class_name(obj_class(beg)))));
    }
    // range_each_func: an inclusive range stops at the element comparing equal to
    // the end without calling #succ on it
    let mut v = beg;
    loop {
        let mut last = false;
        if !end.is_nil() {
            let c = compare(th, v, end)?;
            if c.is_gt() || excl && c.is_eq() {
                break;
            }
            last = c.is_eq();
        }
        yield1(th, b, v)?;
        if last {
            break;
        }
        v = call(th, v, sym::SUCC, &[])?;
    }
    Ok(s)
}
fn r_reverse_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reverse_each", &[]);
    let r = rr(s);
    if r.beg.is_fixnum() && r.end.is_fixnum() {
        let (b0, mut e) = (r.beg.as_fixnum(), r.end.as_fixnum() - r.excl as i64);
        while e >= b0 {
            yield1(th, b, Value::fixnum(e))?;
            e -= 1;
        }
        return Ok(s);
    }
    if r.end.is_nil() {
        return Err(th.type_error(format!("can't iterate from {}", class_name(obj_class(r.end)))));
    }
    if (r.beg.is_nil() || is_integer(r.beg)) && is_integer(r.end) {
        let (beg, end, excl) = (r.beg, r.end, r.excl);
        let mut e = if excl { int_binop(th, IntOp::Sub, end, Value::fixnum(1))? } else { end };
        loop {
            if !beg.is_nil() && compare(th, e, beg)?.is_lt() {
                return Ok(s);
            }
            yield1(th, b, e)?;
            e = int_binop(th, IntOp::Sub, e, Value::fixnum(1))?;
        }
    }
    // otherwise Enumerable#reverse_each (Range#each raises for non-iterable ranges)
    let v = crate::enumerable::to_vec(th, s)?;
    for x in v.into_iter().rev() {
        yield1(th, b, x)?;
    }
    Ok(s)
}
pub fn cover(th: &mut Thread, s: Value, v: Value) -> R<bool> {
    let r = rr(s);
    let (b, e, x) = (r.beg, r.end, r.excl);
    if !b.is_nil() {
        let c = call(th, b, sym::CMP, &[v])?;
        if c.is_nil() || c.is_fixnum() && c.as_fixnum() > 0 {
            return Ok(false);
        }
    }
    if !e.is_nil() {
        let c = call(th, v, sym::CMP, &[e])?;
        if c.is_nil() {
            return Ok(false);
        }
        let ci = c.as_fixnum();
        if ci > 0 || x && ci == 0 {
            return Ok(false);
        }
    }
    Ok(true)
}
/// range.c BSEARCH_CHECK: Ok(None) = the block answered 0 (return `val`),
/// Ok(Some(smaller)) otherwise; `sat` records the last `true` value.
fn bs_check(th: &mut Thread, b: Value, val: Value, sat: &mut Value) -> R<Option<bool>> {
    let v = yield1(th, b, val)?;
    if v.is_fixnum() {
        if v.as_fixnum() == 0 {
            return Ok(None);
        }
        return Ok(Some(v.as_fixnum() < 0));
    }
    if v == Value::TRUE {
        *sat = val;
        return Ok(Some(true));
    }
    if !v.truthy() {
        return Ok(Some(false));
    }
    if is_a(v, vm().c.numeric) {
        let c = call(th, v, sym::CMP, &[Value::fixnum(0)])?;
        let c = cmp_to_i(th, c, v, Value::fixnum(0))?;
        if c == 0 {
            return Ok(None);
        }
        return Ok(Some(c < 0));
    }
    Err(th.type_error(format!("wrong argument type {} (must be numeric, true, false or nil)", class_name(obj_class(v)))))
}
fn f2o(f: f64) -> i64 {
    let b = f.abs().to_bits() as i64;
    if f < 0.0 { -b } else { b }
}
fn o2f(i: i64) -> f64 {
    if i < 0 { -f64::from_bits((-i) as u64) } else { f64::from_bits(i as u64) }
}
/// range.c BSEARCH over i64 (fixnums, or floats mapped to ordered ints).
fn bs_i64(th: &mut Thread, b: Value, mut low: i64, mut high: i64, excl: bool, conv: fn(i64) -> Value) -> R {
    let mut sat = Value::NIL;
    if !excl {
        high += 1;
    }
    low -= 1;
    while low + 1 < high {
        let mid = if (high < 0) == (low < 0) { low + (high - low) / 2 } else { (low + high) / 2 };
        let val = conv(mid);
        match bs_check(th, b, val, &mut sat)? {
            None => return Ok(val),
            Some(true) => high = mid,
            Some(false) => low = mid,
        }
    }
    Ok(sat)
}
fn is_integer_p(th: &mut Thread, v: Value) -> R<bool> {
    if is_integer(v) {
        return Ok(true);
    }
    if v.is_nil() {
        return Ok(false);
    }
    Ok(call_opt(th, v, intern("integer?"), &[])?.is_some_and(|r| r.truthy()))
}
/// range.c bsearch_integer_range (any Integers).
fn bs_int_range(th: &mut Thread, b: Value, beg: Value, end: Value, excl: bool) -> R {
    let mut sat = Value::NIL;
    let mut low = call(th, beg, intern("to_int"), &[])?;
    let mut high = call(th, end, intern("to_int"), &[])?;
    if !excl {
        high = call(th, high, intern("+"), &[Value::fixnum(1)])?;
    }
    low = call(th, low, intern("-"), &[Value::fixnum(1)])?;
    loop {
        let sum = call(th, high, intern("+"), &[low])?;
        let mid = call(th, sum, intern("div"), &[Value::fixnum(2)])?;
        let c = call(th, low, sym::CMP, &[mid])?;
        if cmp_to_i(th, c, low, mid)? >= 0 {
            break;
        }
        match bs_check(th, b, mid, &mut sat)? {
            None => return Ok(mid),
            Some(true) => high = mid,
            Some(false) => low = mid,
        }
    }
    Ok(sat)
}
fn r_bsearch(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let r = rr(s);
    let (mut beg, mut end, excl) = (r.beg, r.end, r.excl);
    if b.is_nil() {
        // CRuby checks the endpoint types before RETURN_ENUMERATOR
        let ok = (beg.is_fixnum() && end.is_fixnum())
            || is_float(beg)
            || is_float(end)
            || (is_integer_p(th, beg)? && (end.is_nil() || is_integer_p(th, end)?))
            || (beg.is_nil() && is_integer_p(th, end)?);
        if !ok {
            return Err(th.type_error(format!("can't do binary search for {}", class_name(obj_class(beg)))));
        }
    }
    need_block!(th, b, s, "bsearch", &[]);
    let fx = |i: i64| Value::fixnum(i);
    if beg.is_fixnum() && end.is_fixnum() {
        return bs_i64(th, b, beg.as_fixnum(), end.as_fixnum(), excl, fx);
    }
    if is_float(beg) || is_float(end) {
        let lo = if beg.is_nil() { f64::NEG_INFINITY } else { expect_f64(th, beg)? };
        let hi = if end.is_nil() { f64::INFINITY } else { expect_f64(th, end)? };
        return bs_i64(th, b, f2o(lo), f2o(hi), excl, |i| float_new(o2f(i)));
    }
    let mut sat = Value::NIL;
    if is_integer_p(th, beg)? && is_integer_p(th, end)? {
        return bs_int_range(th, b, beg, end, excl);
    }
    if is_integer_p(th, beg)? && end.is_nil() {
        let mut diff = Value::fixnum(1);
        loop {
            let mid = call(th, beg, intern("+"), &[diff])?;
            match bs_check(th, b, mid, &mut sat)? {
                None => return Ok(mid),
                Some(true) => {
                    if beg.is_fixnum() && mid.is_fixnum() {
                        return bs_i64(th, b, beg.as_fixnum(), mid.as_fixnum(), false, fx);
                    }
                    return bs_int_range(th, b, beg, mid, false);
                }
                Some(false) => {}
            }
            diff = call(th, diff, intern("*"), &[Value::fixnum(2)])?;
            beg = mid;
        }
    }
    if beg.is_nil() && is_integer_p(th, end)? {
        let mut diff = Value::fixnum(-1);
        loop {
            let mid = call(th, end, intern("+"), &[diff])?;
            match bs_check(th, b, mid, &mut sat)? {
                None => return Ok(mid),
                Some(false) => {
                    if mid.is_fixnum() && end.is_fixnum() {
                        return bs_i64(th, b, mid.as_fixnum(), end.as_fixnum(), false, fx);
                    }
                    return bs_int_range(th, b, mid, end, false);
                }
                Some(true) => {}
            }
            diff = call(th, diff, intern("*"), &[Value::fixnum(2)])?;
            end = mid;
        }
    }
    Err(th.type_error(format!("can't do binary search for {}", class_name(obj_class(beg)))))
}
fn r_include(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let r = rr(s);
    if is_string(r.beg) || is_string(r.end) {
        if !(is_string(r.beg) && is_string(r.end)) {
            if r.beg.is_nil() || r.end.is_nil() {
                return Err(th.type_error("cannot determine inclusion in beginless/endless ranges"));
            }
        } else {
            // rb_str_include_range_p
            let v = if is_string(a[0]) {
                a[0]
            } else if a[0].is_heap() && respond_to(a[0], intern("to_str"), true) {
                let v = call_str(th, a[0], "to_str", &[])?;
                if !is_string(v) {
                    let c = class_name(obj_class(a[0]));
                    return Err(th.type_error(format!("can't convert {} to String ({}#to_str gives {})", c, c, class_name(obj_class(v)))));
                }
                v
            } else {
                return Ok(Value::FALSE);
            };
            let one = |v: Value| rstr(v).s.len() == 1 && rstr(v).s[0].is_ascii();
            if !(one(r.beg) && one(r.end) && one(v)) {
                let m = find_method(vm().c.enumerable, intern("include?")).unwrap();
                return invoke(th, s, m, &[v], Value::NIL, false);
            }
            return Ok(bool_v(cover(th, s, v)?));
        }
    }
    // range_include_internal: linear (numeric, Time) or to_int-able bounds use cover?
    let linear = |v: Value| is_a(v, vm().c.numeric) || class_name(obj_class(v)) == "Time";
    let to_intable = |v: Value| v.is_heap() && respond_to(v, intern("to_int"), true);
    if linear(r.beg) || linear(r.end) || to_intable(r.beg) || to_intable(r.end) {
        return Ok(bool_v(cover(th, s, a[0])?));
    }
    // compat12: (nil..nil) includes every linear object (Numeric, Time)
    if r.beg.is_nil() && r.end.is_nil() && linear(a[0]) {
        return Ok(Value::TRUE);
    }
    if r.beg.is_nil() || r.end.is_nil() {
        return Err(th.type_error("cannot determine inclusion in beginless/endless ranges"));
    }
    let m = find_method(vm().c.enumerable, intern("include?")).unwrap();
    invoke(th, s, m, a, Value::NIL, false)
}
/// range.c r_less for cover?: -1/0/1, i64::MAX when not comparable.
fn cmp_or_max(th: &mut Thread, a: Value, b: Value) -> R<i64> {
    let r = call(th, a, sym::CMP, &[b])?;
    if r.is_nil() {
        return Ok(i64::MAX);
    }
    Ok(cmp_to_i(th, r, a, b)?.signum())
}
fn r_cover(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_range(a[0]) {
        // r_cover_range_p
        let (me, o) = (rr(s), rr(a[0]));
        let (beg, end, excl) = (me.beg, me.end, me.excl);
        let (vb, ve, vx) = (o.beg, o.end, o.excl);
        if !end.is_nil() && ve.is_nil() || !beg.is_nil() && vb.is_nil() {
            return Ok(Value::FALSE);
        }
        if !vb.is_nil() && !ve.is_nil() && cmp_or_max(th, vb, ve)? > (if vx { -1 } else { 0 }) {
            return Ok(Value::FALSE);
        }
        if !vb.is_nil() && !cover(th, s, vb)? {
            return Ok(Value::FALSE);
        }
        // nil <=> x is nil: counts as "greater" (CRuby INT_MAX), so endless self covers
        let ce = cmp_or_max(th, end, ve)?;
        if excl == vx {
            return Ok(bool_v(ce >= 0));
        } else if excl {
            return Ok(bool_v(ce > 0));
        } else if ce >= 0 {
            return Ok(Value::TRUE);
        }
        let max = match call_str(th, a[0], "max", &[]) {
            Ok(m) => m,
            Err(e) => {
                if is_a(th.head.pending, vm().c.type_error) {
                    th.clear_pending();
                    return Ok(Value::FALSE);
                }
                return Err(e);
            }
        };
        if max.is_nil() {
            return Ok(Value::FALSE);
        }
        let c = cmp_or_max(th, end, max)?;
        return Ok(bool_v(c >= 0));
    }
    Ok(bool_v(cover(th, s, a[0])?))
}
fn r_size(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let r = rr(s);
    let (b, e, x) = (r.beg, r.end, r.excl);
    if !is_integer(b) && !(is_float(b) && false) {
        if b.is_nil() && (is_integer(e) || is_float(e)) {
            return Err(th.type_error("can't iterate from NilClass"));
        }
        if is_float(b) {
            return Err(th.type_error("can't iterate from Float"));
        }
        return Ok(Value::NIL);
    }
    if e.is_nil() {
        return Ok(float_new(f64::INFINITY));
    }
    if is_float(e) {
        let f = float_val(e);
        if f.is_infinite() {
            return Ok(float_new(f64::INFINITY));
        }
        let n = (f.floor() as i64) - int_to_i64(b).unwrap_or(0) + 1 - if x && f.fract() == 0.0 { 1 } else { 0 };
        return Ok(fix(n.max(0)));
    }
    if !is_integer(e) {
        return Ok(Value::NIL);
    }
    let d = int_binop(th, IntOp::Sub, e, b)?;
    let n = int_binop(th, IntOp::Add, d, Value::fixnum(if x { 0 } else { 1 }))?;
    Ok(if int_is_neg(n) { Value::fixnum(0) } else { n })
}
fn r_first(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        let b = rr(s).beg;
        if b.is_nil() {
            return Err(th.range_error("cannot get the first element of beginless range"));
        }
        return Ok(b);
    }
    let m = find_method(vm().c.enumerable, intern("first")).unwrap();
    invoke(th, s, m, a, Value::NIL, false)
}
fn r_last(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        let e = rr(s).end;
        if e.is_nil() {
            return Err(th.range_error("cannot get the last element of endless range"));
        }
        return Ok(e);
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative array size"));
    }
    let v = crate::enumerable::to_vec(th, s)?;
    let n = n as usize;
    Ok(ary_new(v[v.len().saturating_sub(n)..].to_vec()))
}
fn r_minmax(th: &mut Thread, s: Value, a: &[Value], b: Value, max: bool) -> R {
    let r = rr(s);
    let (beg, end, x) = (r.beg, r.end, r.excl);
    let (what, open_side, open) = if max { ("maximum", "endless", end.is_nil()) } else { ("minimum", "beginless", beg.is_nil()) };
    // min(n)/max(n) of an Integer range: computed, not iterated (CRuby: huge ranges);
    // also for max(n) of a beginless / min(n) of an endless Integer range
    let int_n = b.is_nil() && a.len() == 1 && (is_integer(beg) || max && beg.is_nil()) && (is_integer(end) || !max && end.is_nil());
    if open {
        return Err(th.range_error(format!("cannot get the {} of {} range", what, open_side)));
    }
    if int_n && (beg.is_nil() || end.is_nil()) {
        let n = expect_int(th, a[0])?;
        if n < 0 {
            return Err(th.arg_error(format!("negative size ({})", n)));
        }
        let out = ary_new(vec![]);
        let mut cur = if max { if x { int_binop(th, IntOp::Sub, end, Value::fixnum(1))? } else { end } } else { beg };
        for _ in 0..n {
            ary_push(out, cur);
            cur = int_binop(th, if max { IntOp::Sub } else { IntOp::Add }, cur, Value::fixnum(1))?;
        }
        return Ok(out);
    }
    if b.is_nil() && a.len() == 1 && is_integer(beg) && is_integer(end) {
        let n = expect_int(th, a[0])?;
        if n < 0 {
            return Err(th.arg_error(format!("negative size ({})", n)));
        }
        let last = if x { int_binop(th, IntOp::Sub, end, Value::fixnum(1))? } else { end };
        let out = ary_new(vec![]);
        let mut cur = if max { last } else { beg };
        for _ in 0..n {
            if call(th, beg, sym::GT, &[last])?.truthy() || call(th, cur, sym::LT, &[beg])?.truthy() || call(th, cur, sym::GT, &[last])?.truthy() {
                break;
            }
            ary_push(out, cur);
            cur = int_binop(th, if max { IntOp::Sub } else { IntOp::Add }, cur, Value::fixnum(1))?;
        }
        return Ok(out);
    }
    // range_max/range_min: a block, an argument, or an exclusive non-numeric end
    // (max) go through Enumerable (iteration)
    let nm = is_a(end, vm().c.numeric);
    if b.truthy() || !a.is_empty() || (max && x && !nm) {
        let (other, other_open) = if max { ("beginless", beg.is_nil()) } else { ("endless", end.is_nil()) };
        if other_open && b.truthy() {
            return Err(th.range_error(format!("cannot get the {} of {} range with custom comparison method", what, other)));
        }
        let m = find_method(vm().c.enumerable, intern(if max { "max" } else { "min" })).unwrap();
        return invoke(th, s, m, a, b, false);
    }
    if beg.is_nil() || end.is_nil() {
        if !max {
            return Ok(beg);
        }
        if x {
            if !is_integer(end) {
                return Err(th.type_error("cannot exclude non Integer end value"));
            }
            return int_binop(th, IntOp::Sub, end, Value::fixnum(1));
        }
        return Ok(end);
    }
    let c = compare(th, beg, end)?;
    if c.is_gt() || x && c.is_eq() {
        return Ok(Value::NIL);
    }
    if !max {
        return Ok(beg);
    }
    if x {
        if !is_integer(end) {
            return Err(th.type_error("cannot exclude non Integer end value"));
        }
        if !is_integer(beg) {
            return Err(th.type_error("cannot exclude end value with non Integer begin value"));
        }
        return int_binop(th, IntOp::Sub, end, Value::fixnum(1));
    }
    Ok(end)
}
fn r_step(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    r_step_impl(th, s, a, b, false)
}
fn r_pct(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    r_step_impl(th, s, a, b, true)
}
/// range.c r_less: `a <=> b` as -1/0/1, i64::MAX when not comparable.
fn r_less(th: &mut Thread, a: Value, b: Value) -> R<i64> {
    let r = call(th, a, sym::CMP, &[b])?;
    if r.is_nil() {
        return Ok(i64::MAX);
    }
    let c = cmp_to_i(th, r, a, b)?;
    Ok(c.signum())
}
fn empty_region(th: &mut Thread, b: Value, e: Value, excl: bool) -> R<bool> {
    if b.is_nil() || e.is_nil() {
        return Ok(false);
    }
    let l = r_less(th, b, e)?;
    Ok(l > 0 || (excl && l == 0))
}
/// Range#overlap? (range.c range_overlap).
fn r_overlap(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if !is_a(o, vm().c.range) {
        return Err(th.type_error(format!("wrong argument type {} (expected Range)", class_name(obj_class(o)))));
    }
    let (sb, se, sx) = (rr(s).beg, rr(s).end, rr(s).excl);
    let (ob, oe, ox) = (rr(o).beg, rr(o).end, rr(o).excl);
    if empty_region(th, sb, oe, ox)? || empty_region(th, ob, se, sx)? {
        return Ok(Value::FALSE);
    }
    if !sb.is_nil() && !ob.is_nil() {
        let c = call(th, sb, sym::CMP, &[ob])?;
        if c.is_nil() {
            return Ok(Value::FALSE);
        }
        if cmp_to_i(th, c, sb, ob)? == 0 {
            return Ok(Value::TRUE);
        }
    } else if sb.is_nil() && !se.is_nil() && ob.is_nil() && !oe.is_nil() {
        let c = call(th, se, sym::CMP, &[oe])?;
        return Ok(bool_v(!c.is_nil()));
    }
    if empty_region(th, sb, se, sx)? || empty_region(th, ob, oe, ox)? {
        return Ok(Value::FALSE);
    }
    Ok(Value::TRUE)
}
/// Range#step / Range#% (CRuby 3.4 range_step).
fn r_step_impl(th: &mut Thread, s: Value, a: &[Value], b: Value, pct: bool) -> R {
    check_args(th, a, 0, 1)?;
    let r = rr(s);
    let (beg, end, x) = (r.beg, r.end, r.excl);
    let numeric = |v: Value| is_a(v, vm().c.numeric);
    let (b_num, e_num) = (numeric(beg), numeric(end));
    let (str_b, sym_b) = (is_string(beg), is_symbol(beg));
    let st = match a.first() {
        Some(&v) => v,
        None if b_num || str_b || sym_b || (beg.is_nil() && e_num) => Value::fixnum(1),
        None => return Err(th.arg_error("step is required for non-numeric ranges")),
    };
    let st_num = numeric(st);
    if st_num && b_num && rb_eq(th, st, Value::fixnum(0))? {
        return Err(th.arg_error("step can't be 0"));
    }
    if b.is_nil() {
        if st_num && ((b_num && (end.is_nil() || e_num)) || (beg.is_nil() && e_num)) {
            if pct {
                return Ok(crate::enumerator::arith_seq_pct(beg, end, st, x));
            }
            let q = crate::enumerator::arith_seq(beg, end, st, x, true);
            return Ok(if a.is_empty() { crate::enumerator::arith_seq_nostep(q) } else { q });
        }
        if beg.is_nil() {
            return Err(th.arg_error("#step for non-numeric beginless ranges is meaningless"));
        }
        return crate::enumerator::make_enum(th, s, intern(if pct { "%" } else { "step" }), a.to_vec(), Value::NIL);
    }
    if beg.is_nil() {
        return Err(th.arg_error("#step iteration for beginless ranges is meaningless"));
    }
    let ints = is_integer(beg) && (end.is_nil() || is_integer(end)) && is_integer(st);
    let floats = b_num && st_num && (is_float(beg) || is_float(end) || is_float(st));
    if ints || floats {
        let q = crate::enumerator::arith_seq(beg, end, st, x, true);
        call_blk(th, q, sym::EACH, &[], b)?;
        return Ok(s);
    }
    if (str_b || sym_b) && st.is_fixnum() {
        // pre-3.4 behaviour kept for String/Symbol with an Integer step: every n-th
        // element of #each (CRuby step_i counter)
        r_each(th, s, &[], native_proc_step(b, st.as_fixnum()))?;
        return Ok(s);
    }
    let plus = intern("+");
    let mut v = beg;
    if end.is_nil() {
        loop {
            yield1(th, b, v)?;
            v = call(th, v, plus, &[st])?;
        }
    }
    if b_num && st_num && r_less(th, st, Value::fixnum(0))? < 0 {
        // iterate backwards, like ArithmeticSequence
        loop {
            let c = r_less(th, end, v)?;
            if x { if c >= 0 { break; } } else if c > 0 { break; }
            yield1(th, b, v)?;
            if c == 0 {
                break;
            }
            v = call(th, v, plus, &[st])?;
        }
        return Ok(s);
    }
    let dir = r_less(th, beg, end)?;
    if dir == 0 {
        if !x {
            yield1(th, b, v)?;
        }
        return Ok(s);
    }
    let nxt = call(th, beg, plus, &[st])?;
    if dir == r_less(th, beg, nxt)? {
        loop {
            let c = r_less(th, v, end)?;
            if x { if c != dir { break; } } else if c != dir && c != 0 { break; }
            yield1(th, b, v)?;
            if c == 0 {
                break;
            }
            v = call(th, v, plus, &[st])?;
        }
    }
    Ok(s)
}
fn native_proc_step(b: Value, n: i64) -> Value {
    let st = ary_new(vec![b, Value::fixnum(n), Value::fixnum(1)]);
    native_proc(
        |th, p, a, _| {
            // CRuby step_i: iter[0] counts down to 0, then restarts at the step
            let st = rproc(p).extra;
            let k = ary_ref(st)[2].as_fixnum() - 1;
            if k == 0 {
                let n = ary_ref(st)[1];
                ary_set(st, 2, n);
                let b = ary_ref(st)[0];
                return yield_(th, b, a);
            }
            ary_set(st, 2, Value::fixnum(k));
            Ok(Value::NIL)
        },
        st,
        -1,
        false,
    )
}
fn r_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if !is_range(o) {
        return Ok(Value::FALSE);
    }
    let (x, y) = (rr(s), rr(o));
    Ok(bool_v(x.excl == y.excl && rb_eq(th, x.beg, y.beg)? && rb_eq(th, x.end, y.end)?))
}
/// compat11: Range#eql? compares the endpoints with eql? (CRuby range_eql)
fn r_eql(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if !is_range(o) {
        return Ok(Value::FALSE);
    }
    let (x, y) = (rr(s), rr(o));
    let (xb, xe, yb, ye) = (x.beg, x.end, y.beg, y.end);
    Ok(bool_v(x.excl == y.excl && call(th, xb, intern("eql?"), &[yb])?.truthy() && call(th, xe, intern("eql?"), &[ye])?.truthy()))
}
fn r_to_a(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if rr(s).end.is_nil() {
        return Err(th.range_error("cannot convert endless range to an array"));
    }
    let r = rr(s);
    if r.beg.is_fixnum() && r.end.is_fixnum() {
        let (b, e) = (r.beg.as_fixnum(), r.end.as_fixnum() - r.excl as i64);
        return Ok(ary_new((b..=e).map(Value::fixnum).collect()));
    }
    Ok(ary_new(crate::enumerable::to_vec(th, s)?))
}
fn r_sum(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let r = rr(s);
    if b.is_nil() && a.is_empty() && is_integer(r.beg) && is_integer(r.end) {
        let e = if r.excl { int_binop(th, IntOp::Sub, r.end, Value::fixnum(1))? } else { r.end };
        if int_cmp(e, r.beg).is_lt() {
            return Ok(Value::fixnum(0));
        }
        let n = int_binop(th, IntOp::Sub, e, r.beg)?;
        let n = int_binop(th, IntOp::Add, n, Value::fixnum(1))?;
        let t = int_binop(th, IntOp::Add, r.beg, e)?;
        let p = int_binop(th, IntOp::Mul, n, t)?;
        return int_binop(th, IntOp::Div, p, Value::fixnum(2));
    }
    let v = crate::enumerable::to_vec(th, s)?;
    call_blk(th, ary_new(v), intern("sum"), a, b)
}
fn r_hash(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let r = rr(s);
    // (the exclude_end? bit above the two bits the fixnum shift drops)
    let h = key_hash(th, r.beg, false)? ^ key_hash(th, r.end, false)?.rotate_left(13) ^ ((r.excl as u64) << 7);
    Ok(Value::fixnum((h >> 2) as i64))
}
pub fn init() {
    let c = &vm().c;
    let rc = c.range;
    include_module(main_thread(), rc, c.enumerable).ok();
    def_s(rc, "new", -1, r_new);
    cdata(rc).alloc = Some(r_alloc);
    def_private(rc, "initialize", -1, r_initialize);
    for (n, ar, f) in [
        ("first", -1, r_first as RFn),
        ("begin", 0, |_, s, _, _| Ok(rr(s).beg)),
        ("end", 0, |_, s, _, _| Ok(rr(s).end)),
        ("last", -1, r_last),
        ("min", -1, |th, s, a, b| r_minmax(th, s, a, b, false)),
        ("minmax", 0, |th, s, a, b| {
            if b.truthy() {
                let m = find_method(vm().c.enumerable, intern("minmax")).unwrap();
                return invoke(th, s, m, a, b, false);
            }
            let lo = r_minmax(th, s, &[], Value::NIL, false)?;
            let hi = r_minmax(th, s, &[], Value::NIL, true)?;
            Ok(ary_new(vec![lo, hi]))
        }),
        ("max", -1, |th, s, a, b| r_minmax(th, s, a, b, true)),
        ("exclude_end?", 0, |_, s, _, _| Ok(bool_v(rr(s).excl))),
        ("each", 0, r_each),
        ("reverse_each", 0, r_reverse_each),
        ("to_s", 0, |th, s, _, _| r_inspect_impl(th, s, false)),
        ("inspect", 0, |th, s, _, _| r_inspect_impl(th, s, true)),
        ("include?", 1, r_include),
        ("bsearch", 0, r_bsearch),
        ("member?", 1, r_include),
        ("===", 1, |th, s, a, _| Ok(bool_v(cover(th, s, a[0])?))),
        ("cover?", 1, r_cover),
        ("overlap?", 1, r_overlap),
        ("to_set", -1, |th, s, a, b| {
            if rr(s).end.is_nil() {
                return Err(th.range_error("cannot convert endless range to a set"));
            }
            match find_method(vm().c.enumerable, intern("to_set")) {
                Some(m) => invoke(th, s, m, a, b, false),
                None => Err(raise_no_method(th, s, intern("to_set"), false, None)),
            }
        }),
        ("size", 0, r_size),
        ("count", -1, |th, s, a, b| if a.is_empty() && b.is_nil() && (rr(s).beg.is_nil() || rr(s).end.is_nil()) { Ok(float_new(f64::INFINITY)) } else if a.is_empty() && b.is_nil() && (is_integer(rr(s).beg) || rr(s).end.is_nil()) { r_size(th, s, a, b) } else { let m = find_method(vm().c.enumerable, intern("count")).unwrap(); invoke(th, s, m, a, b, false) }),
        ("step", -1, r_step),
        ("%", 1, r_pct),
        ("==", 1, r_eq),
        ("eql?", 1, r_eql),
        ("hash", 0, r_hash),
        ("to_a", 0, r_to_a),
        ("to_ary", 0, r_to_a),
        ("entries", 0, r_to_a),
        ("sum", -1, r_sum),
        ("dup", 0, |th, s, _, _| crate::kernel::obj_dup(th, s)),
    ] {
        def(rc, n, ar, f);
    }
    undef_method(rc, intern("to_ary"));
}
