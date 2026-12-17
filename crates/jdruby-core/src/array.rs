//! Array.
use crate::util::*;
use jdruby_runtime::*;
use std::cell::RefCell;

thread_local! { static INSPECTING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) }; }
pub fn in_inspect(v: Value) -> bool {
    INSPECTING.with(|s| s.borrow().contains(&v.0))
}
thread_local! { static RECURSING: RefCell<Vec<(u64, u64, u8)>> = const { RefCell::new(Vec::new()) }; }
/// CRuby exec_recursive(_paired): runs `f` unless `(a, b, tag)` is already being
/// processed on this thread, in which case `on_rec` is returned.
pub fn exec_recursive<T>(a: Value, b: Value, tag: u8, on_rec: T, f: impl FnOnce() -> R<T>) -> R<T> {
    let key = (a.0, b.0, tag);
    if RECURSING.with(|s| s.borrow().contains(&key)) {
        return Ok(on_rec);
    }
    RECURSING.with(|s| s.borrow_mut().push(key));
    let r = f();
    RECURSING.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(i) = s.iter().rposition(|k| *k == key) {
            s.remove(i);
        }
    });
    r
}
fn modify(th: &mut Thread, a: Value) -> R<()> {
    check_frozen(th, a)
}
// reads must not dirty the array (ary() remembers it whole for the GC)
// (ax1: both read a SPARSE Array without making it dense)
fn len(a: Value) -> usize {
    ary_len(a)
}
fn get(a: Value, i: usize) -> Option<Value> {
    ary_get(a, i)
}
fn new_like(_a: Value, v: Vec<Value>) -> Value {
    ary_new(v)
}
/// Plain Array of elements `[start, start + n)` of `s` (yj9: copy-on-write
/// shared with `s` when long, obj.rs ary_sub_shared).
fn sub(s: Value, start: usize, n: usize) -> Value {
    ary_sub_shared(s, start, n, vm().c.array)
}
fn a_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(ary_new_class(vec![], c))
}
/// CRuby: ArgumentError above ARY_MAX_SIZE, NoMemoryError when the allocation fails.
pub fn check_ary_size(th: &mut Thread, n: u64) -> R<()> {
    const ARY_MAX: u64 = (i64::MAX as u64) / 8;
    if n > ARY_MAX {
        return Err(th.arg_error("array size too big"));
    }
    if n > 1 << 24 {
        let mut probe: Vec<Value> = Vec::new();
        if probe.try_reserve_exact(n as usize).is_err() || n > (1 << 34) {
            return Err(th.raise(vm().c.no_memory_error, "failed to allocate memory"));
        }
    }
    Ok(())
}
fn a_init(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 0, 2)?;
    modify(th, s)?;
    ary(s).clear();
    if a.is_empty() {
        if b.truthy() {
            crate::kernel::warn_at_caller(th, "given block not used", true)?;
        }
        return Ok(s);
    }
    if a.len() == 1 && !a[0].is_fixnum() {
        if let Some(src) = check_ary(th, a[0])? {
            ary_replace(s, ary(src).clone());
            return Ok(s);
        }
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative array size"));
    }
    check_ary_size(th, n as u64)?;
    if b.truthy() {
        if a.len() == 2 {
            crate::kernel::warn_at_caller(th, "block supersedes default value argument", false)?;
        }
        for i in 0..n {
            let v = yield1(th, b, fix(i))?;
            ary_push(s, v);
        }
    } else {
        let v = arg(a, 1);
        // ax1: a long all-nil Array is born SPARSE (no storage until used)
        if v.is_nil() && n as usize >= SPARSE_NEW_MIN && ary_make_sparse(s, n as usize, true) {
            return Ok(s);
        }
        ary_replace(s, vec![v; n as usize]);
    }
    jdruby_runtime::obj::ary_pack(s);
    Ok(s)
}
fn a_s_aref(_th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    Ok(ary_new_class(a.to_vec(), c))
}
pub fn ary_inspect(th: &mut Thread, s: Value) -> R {
    if in_inspect(s) {
        return Ok(str_from("[...]"));
    }
    if len(s) == 0 {
        return Ok(str_from_vec(b"[]".to_vec(), ENC_ASCII));
    }
    INSPECTING.with(|x| x.borrow_mut().push(s.0));
    let r = (|| {
        let mut out = b"[".to_vec();
        let mut i = 0;
        while let Some(v) = get(s, i) {
            if i > 0 {
                out.extend_from_slice(b", ");
            }
            out.extend_from_slice(&inspect_bytes(th, v)?);
            i += 1;
        }
        out.push(b']');
        Ok(str_from_vec(out, ENC_UTF8))
    })();
    INSPECTING.with(|x| x.borrow_mut().pop());
    r
}
fn a_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    ary_inspect(th, s)
}
fn aref_impl(th: &mut Thread, s: Value, a: &[Value]) -> R {
    check_args(th, a, 1, 2)?;
    let n = len(s);
    if a.len() == 2 {
        let (st, l) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        let st = if st < 0 { st + n as i64 } else { st };
        if st < 0 || st as usize > n || l < 0 {
            return Ok(Value::NIL);
        }
        let e = (st + l).min(n as i64) as usize;
        return Ok(sub(s, st as usize, e - st as usize));
    }
    let i = a[0];
    if i.is_fixnum() {
        return Ok(norm_index(i.as_fixnum(), n).and_then(|k| get(s, k)).unwrap_or(Value::NIL));
    }
    if is_range(i) {
        return Ok(match range_beg_len(th, i, n)? {
            Some((b, l)) => sub(s, b, l),
            None => Value::NIL,
        });
    }
    if typed::<crate::enumerator::ArithSeq>(i).is_some() {
        let q = typed::<crate::enumerator::ArithSeq>(i).unwrap();
        // rb_arithmetic_sequence_beg_len_step + rb_ary_subseq_step
        let (mut b, mut e, st, mut ex) = (q.beg, q.end, q.step, q.excl);
        let step = if st.is_nil() { 1 } else { expect_int(th, st)? };
        if step < 0 {
            if ex && !e.is_nil() {
                e = Value::fixnum(expect_int(th, e)? + 1);
                ex = false;
            }
            std::mem::swap(&mut b, &mut e);
        }
        let len = n as i64;
        let bi = if b.is_nil() { 0 } else { expect_int(th, b)? };
        let ei = if e.is_nil() { -1 } else { expect_int(th, e)? };
        let excl = ex && !e.is_nil();
        let strict = !(-1..=1).contains(&step);
        let comp = (|| {
            let mut bb = bi;
            let mut ee = ei;
            if bb < 0 {
                bb += len;
                if bb < 0 {
                    return None;
                }
            }
            if ee < 0 {
                ee += len;
            }
            if !excl {
                ee += 1;
            }
            if !strict {
                if bb > len {
                    return None;
                }
                ee = ee.min(len);
            }
            Some((bb, (ee - bb).max(0)))
        })();
        let (beg, mut l) = match comp {
            Some((bb, l)) if !strict || (bb <= len && l <= len) => (bb, l),
            None if !strict => return Ok(Value::NIL),
            _ => {
                let ins = inspect_str(th, i)?;
                return Err(th.raise(vm().c.range_error, format!("{} out of range", ins)));
            }
        };
        if step == 0 {
            return Err(th.arg_error("slice step cannot be zero"));
        }
        if beg > len {
            return Ok(Value::NIL);
        }
        if len < l || len < beg + l {
            l = len - beg;
        }
        let src = &ary(s)[..];
        if l <= 0 {
            return Ok(ary_new(vec![]));
        }
        if step > 0 && step >= l {
            return Ok(ary_new(vec![src[beg as usize]]));
        }
        let st2 = if step < 0 && step < -l { -l } else { step };
        let us = st2.abs();
        let cnt = (l + us - 1) / us;
        let mut j = beg + if st2 > 0 { 0 } else { l - 1 };
        let mut v = Vec::with_capacity(cnt as usize);
        for _ in 0..cnt {
            v.push(src[j as usize]);
            j += st2;
        }
        return Ok(ary_new(v));
    }
    let k = expect_int(th, i)?;
    Ok(norm_index(k, n).and_then(|k| get(s, k)).unwrap_or(Value::NIL))
}
fn a_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    aref_impl(th, s, a)
}
fn splice(th: &mut Thread, s: Value, st: i64, l: i64, rep: Vec<Value>) -> R<()> {
    let n = len(s) as i64;
    let st0 = st;
    let st = if st < 0 { st + n } else { st };
    if st < 0 {
        return Err(th.index_error(format!("index {} too small for array; minimum: -{}", st0, n)));
    }
    if l < 0 {
        return Err(th.index_error(format!("negative length ({})", l)));
    }
    let v = ary(s);
    if st as usize > v.len() {
        v.resize(st as usize, Value::NIL);
    }
    let e = ((st + l) as usize).min(v.len());
    for x in rep.iter() {
        wb(s, *x);
    }
    v.splice(st as usize..e, rep);
    Ok(())
}
fn a_aset(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    modify(th, s)?;
    let val = *a.last().unwrap();
    let rep = |th: &mut Thread| -> R<Vec<Value>> { Ok(match check_ary(th, val)? { Some(x) => ary(x).clone(), None => vec![val] }) };
    if a.len() == 3 {
        let (st, l) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        let r = rep(th)?;
        splice(th, s, st, l, r)?;
        return Ok(val);
    }
    if is_range(a[0]) {
        let rr = rrange(a[0]);
        let n = len(s) as i64;
        let b = if rr.beg.is_nil() { 0 } else { expect_int(th, rr.beg)? };
        let b = if b < 0 { b + n } else { b };
        if b < 0 {
            let ins = inspect_str(th, a[0])?;
            return Err(th.range_error(format!("{} out of range", ins)));
        }
        let e = if rr.end.is_nil() { n } else { let e = expect_int(th, rr.end)?; let e = if e < 0 { e + n } else { e }; if rr.excl { e } else { e + 1 } };
        let r = rep(th)?;
        splice(th, s, b, (e - b).max(0), r)?;
        return Ok(val);
    }
    let i = expect_int(th, a[0])?;
    let n = len(s) as i64;
    let k = if i < 0 { i + n } else { i };
    if k < 0 {
        return Err(th.index_error(format!("index {} too small for array; minimum: -{}", i, n)));
    }
    // ax1: SPARSE Arrays store by index; a store far past the end (hole
    // > 1024 elements and index > 4x the capacity) makes the Array SPARSE
    if ary_is_sparse(s) && (k as u64) < SPARSE_MAX as u64 {
        sparse_set(s, k as usize, val);
        return Ok(val);
    }
    let v = ary(s);
    if k as usize >= v.len() {
        let ku = k as usize;
        if ku - v.len() > 1024 && ku / 4 > v.capacity().max(v.len()) && ary_make_sparse(s, v.len(), false) {
            sparse_set(s, ku, val);
            return Ok(val);
        }
        v.resize(k as usize + 1, Value::NIL);
    }
    v[k as usize] = val;
    wb(s, val);
    Ok(val)
}
fn a_fetch(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let i = expect_int(th, a[0])?;
    match norm_index(i, len(s)).and_then(|k| get(s, k)) {
        Some(v) => Ok(v),
        None => {
            if b.truthy() {
                if a.len() > 1 {
                    crate::kernel::warn_at_caller(th, "block supersedes default value argument", false)?;
                }
                return yield1(th, b, a[0]);
            }
            if a.len() > 1 {
                return Ok(a[1]);
            }
            let n = len(s) as i64;
            Err(th.index_error(format!("index {} outside of array bounds: {}...{}", i, if n == 0 { "0".to_string() } else { format!("-{}", n) }, n)))
        }
    }
}
fn take_n(th: &mut Thread, a: &[Value]) -> R<Option<usize>> {
    if a.is_empty() {
        return Ok(None);
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative array size"));
    }
    Ok(Some(n as usize))
}
fn a_first(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    Ok(match take_n(th, a)? {
        None => get(s, 0).unwrap_or(Value::NIL),
        Some(n) => sub(s, 0, n.min(len(s))),
    })
}
fn a_last(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(match take_n(th, a)? {
        None => match len(s) {
            0 => Value::NIL,
            n => get(s, n - 1).unwrap_or(Value::NIL),
        },
        Some(n) => {
            let v = ary(s);
            let k = v.len().saturating_sub(n);
            sub(s, k, v.len() - k)
        }
    })
}
fn a_push(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    for &x in a {
        ary_push(s, x);
    }
    Ok(s)
}
fn a_lshift(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    ary_push(s, a[0]);
    Ok(s)
}
fn a_pop(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    modify(th, s)?;
    match take_n(th, a)? {
        None => Ok(ary(s).pop().unwrap_or(Value::NIL)),
        Some(n) => {
            let v = ary(s);
            let at = v.len().saturating_sub(n);
            Ok(ary_new(v.split_off(at)))
        }
    }
}
fn a_shift(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    modify(th, s)?;
    match take_n(th, a)? {
        None => Ok(if ary(s).is_empty() { Value::NIL } else { ary(s).remove(0) }),
        Some(n) => {
            let v = ary(s);
            let k = n.min(v.len());
            Ok(ary_new(v.drain(..k).collect()))
        }
    }
}
fn a_unshift(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    // yj8: head room of the deque buffer (runtime buf.rs prepend; barriered)
    if ary(s).prepend(a) {
        return Ok(s);
    }
    ary(s).splice(0..0, a.iter().copied());
    for &x in a {
        wb(s, x);
    }
    Ok(s)
}
fn a_insert(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    modify(th, s)?;
    if a.len() == 1 {
        return Ok(s);
    }
    let i = expect_int(th, a[0])?;
    let n = len(s) as i64;
    let pos = if i < 0 { i + n + 1 } else { i };
    if pos < 0 {
        return Err(th.index_error(format!("index {} too small for array; minimum: -{}", i, n + 1)));
    }
    splice(th, s, pos, 0, a[1..].to_vec())?;
    Ok(s)
}
fn a_concat(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let mut all = Vec::new();
    for &o in a {
        let o = expect_ary(th, o)?;
        all.extend_from_slice(ary(o));
    }
    for x in all {
        ary_push(s, x);
    }
    Ok(s)
}
fn a_plus(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = expect_ary(th, a[0])?;
    let mut v = ary(s).clone();
    v.extend_from_slice(ary(o));
    Ok(ary_new(v))
}
/// al3: element sets of uniq / - / | / & are internal tables: String elements
/// are stored as is (CRuby ary_add_hash), not copied+frozen per element.
/// JDRUBY_ARY_HASH_NODUP=0: hash_set (old).
fn ary_hash_add(th: &mut Thread, h: Value, x: Value) -> R<()> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("JDRUBY_ARY_HASH_NODUP").as_deref() != Ok("0")) {
        jdruby_runtime::hash::hash_set_nodup(th, h, x, Value::TRUE)
    } else {
        hash_set(th, h, x, Value::TRUE)
    }
}
fn hash_set_of(th: &mut Thread, v: &[Value]) -> R<Value> {
    let h = hash_new();
    for &x in v {
        ary_hash_add(th, h, x)?;
    }
    Ok(h)
}
/// CRuby SMALL_ARRAY_LEN: set operations on arrays up to this size compare with
/// eql? linearly instead of hashing (no #hash calls).
const SMALL_ARRAY_LEN: usize = 16;
/// rb_ary_includes_by_eql: identical, or `x.eql?(e)`.
fn includes_eql(th: &mut Thread, v: &[Value], x: Value) -> R<bool> {
    for &e in v {
        if e == x || call(th, x, intern("eql?"), &[e])?.truthy() {
            return Ok(true);
        }
    }
    Ok(false)
}
fn a_minus(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut others = Vec::new();
    for &o in a {
        others.push(expect_ary(th, o)?);
    }
    let _g = root_scope();
    root_all(&others);
    let mut hashes = Vec::new();
    for &o in &others {
        hashes.push(if ary_ref(o).len() <= SMALL_ARRAY_LEN { Value::NIL } else { hash_set_of(th, &ary_ref(o).to_vec())? });
    }
    root_all(&hashes);
    let out = ary_new(vec![]);
    'outer: for x in ary_ref(s).to_vec() {
        for (i, &o) in others.iter().enumerate() {
            let found = if hashes[i].is_nil() { includes_eql(th, &ary_ref(o).to_vec(), x)? } else { hash_get(th, hashes[i], x)?.is_some() };
            if found {
                continue 'outer;
            }
        }
        ary_push(out, x);
    }
    Ok(out)
}
fn uniq_vec(th: &mut Thread, v: &[Value], b: Value) -> R<Vec<Value>> {
    let h = hash_new();
    let mut out = Vec::new();
    for &x in v {
        let k = if b.truthy() { yield1(th, b, x)? } else { x };
        if hash_get(th, h, k)?.is_none() {
            ary_hash_add(th, h, k)?;
            out.push(x);
        }
    }
    Ok(out)
}
fn a_and(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut cur: Vec<Value> = ary_ref(s).to_vec();
    let mut deduped = false;
    for &o in a {
        let o = expect_ary(th, o)?;
        let other = ary_ref(o).to_vec();
        let mut next = Vec::new();
        if cur.len() <= SMALL_ARRAY_LEN && other.len() <= SMALL_ARRAY_LEN {
            for x in cur {
                if includes_eql(th, &other, x)? && !includes_eql(th, &next, x)? {
                    next.push(x);
                }
            }
        } else {
            let h = hash_set_of(th, &other)?;
            let seen = hash_new();
            let _g = root_scope();
            root(h);
            root(seen);
            for x in cur {
                if hash_get(th, h, x)?.is_some() && hash_get(th, seen, x)?.is_none() {
                    hash_set(th, seen, x, Value::TRUE)?;
                    next.push(x);
                }
            }
        }
        cur = next;
        deduped = true;
    }
    if !deduped {
        cur = uniq_vec(th, &cur, Value::NIL)?;
    }
    Ok(ary_new(cur))
}
fn a_or(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut all = ary_ref(s).to_vec();
    for &o in a {
        let o = expect_ary(th, o)?;
        all.extend_from_slice(ary_ref(o));
    }
    if all.len() <= SMALL_ARRAY_LEN {
        let mut out = Vec::new();
        for x in all {
            if !includes_eql(th, &out, x)? {
                out.push(x);
            }
        }
        return Ok(ary_new(out));
    }
    Ok(ary_new(uniq_vec(th, &all, Value::NIL)?))
}
fn a_mul(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_string(a[0]) {
        return a_join(th, s, a, Value::NIL);
    }
    // rb_ary_times: rb_check_string_type (#to_str) before the Integer conversion
    if a[0].is_heap() && !is_integer(a[0]) {
        if let Some(sep) = call_opt(th, a[0], sym::TO_STR, &[])? {
            if is_string(sep) {
                return a_join(th, s, &[sep], Value::NIL);
            }
        }
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative argument"));
    }
    Ok(ary_new(ary(s).repeat(n as usize)))
}
fn a_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if !is_array(o) {
        if o.is_heap() && call(th, o, intern("respond_to?"), &[sym::TO_ARY])?.truthy() {
            return Ok(bool_v(call(th, o, sym::EQ, &[s])?.truthy()));
        }
        return Ok(Value::FALSE);
    }
    if len(s) != len(o) {
        return Ok(Value::FALSE);
    }
    if in_inspect(s) {
        return Ok(Value::TRUE);
    }
    INSPECTING.with(|x| x.borrow_mut().push(s.0));
    let r = (|| {
        let mut i = 0;
        while let (Some(x), Some(y)) = (get(s, i), get(o, i)) {
            if !rb_eq(th, x, y)? {
                return Ok(Value::FALSE);
            }
            i += 1;
        }
        Ok(bool_v(len(s) == len(o)))
    })();
    INSPECTING.with(|x| x.borrow_mut().pop());
    r
}
fn a_eql(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(is_array(a[0]) && key_eql(th, s, a[0])?))
}
fn a_hash(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let h = key_hash(th, s, false)?;
    Ok(Value::fixnum((h >> 2) as i64))
}
fn a_cmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = match check_ary(th, a[0])? {
        Some(o) => o,
        None => return Ok(Value::NIL),
    };
    if s == o {
        return Ok(Value::fixnum(0));
    }
    let r = exec_recursive(s, o, 4, None, || {
        let mut i = 0;
        while let (Some(x), Some(y)) = (get(s, i), get(o, i)) {
            let c = call(th, x, sym::CMP, &[y])?;
            if c != Value::fixnum(0) {
                return Ok(Some(c));
            }
            i += 1;
        }
        Ok(Some(Value::fixnum((len(s) as i64 - len(o) as i64).signum())))
    })?;
    Ok(r.unwrap_or(Value::NIL))
}
fn a_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each", &[]);
    let mut i = 0;
    while let Some(v) = get(s, i) {
        yield1(th, b, v)?;
        i += 1;
    }
    Ok(s)
}
fn a_each_index(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_index", &[]);
    let mut i = 0;
    while i < len(s) {
        yield1(th, b, usz(i))?;
        i += 1;
    }
    Ok(s)
}
fn a_each_with_index(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_with_index", &[]);
    let mut i = 0;
    while let Some(v) = get(s, i) {
        yield_(th, b, &[v, usz(i)])?;
        i += 1;
    }
    Ok(s)
}
fn a_reverse_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reverse_each", &[]);
    let mut i = len(s);
    while i > 0 {
        i -= 1;
        if let Some(v) = get(s, i) {
            yield1(th, b, v)?;
        }
        i = i.min(len(s));
    }
    Ok(s)
}
fn a_map(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "map", &[]);
    let out = ary_new(Vec::with_capacity(len(s)));
    let mut i = 0;
    while let Some(v) = get(s, i) {
        let r = yield1(th, b, v)?;
        ary_push(out, r);
        i += 1;
    }
    Ok(out)
}
fn a_map_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "map!", &[]);
    modify(th, s)?;
    let mut i = 0;
    while let Some(v) = get(s, i) {
        let r = yield1(th, b, v)?;
        if i < len(s) {
            ary(s)[i] = r;
            wb(s, r);
        }
        i += 1;
    }
    Ok(s)
}
fn a_select(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "select", &[]);
    let out = ary_new(vec![]);
    let mut i = 0;
    while let Some(v) = get(s, i) {
        if yield1(th, b, v)?.truthy() {
            ary_push(out, v);
        }
        i += 1;
    }
    Ok(out)
}
fn a_reject(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reject", &[]);
    let out = ary_new(vec![]);
    let mut i = 0;
    while let Some(v) = get(s, i) {
        if !yield1(th, b, v)?.truthy() {
            ary_push(out, v);
        }
        i += 1;
    }
    Ok(out)
}
fn filter_in_place(th: &mut Thread, s: Value, b: Value, keep_truthy: bool) -> R<bool> {
    // CRuby select_bang_i/reject_bang_i: walk the live array (it may grow), compact kept
    // elements in place; on a raise, the kept prefix + the unvisited rest stay
    modify(th, s)?;
    let (mut i, mut j) = (0usize, 0usize);
    let res = loop {
        if i >= ary_ref(s).len() {
            break Ok(());
        }
        let v = ary_ref(s)[i];
        match yield1(th, b, v) {
            Err(e) => break Err(e),
            Ok(r) => {
                if r.truthy() == keep_truthy {
                    if j != i && j < ary_ref(s).len() {
                        ary_set(s, j, v);
                    }
                    j += 1;
                }
                i += 1;
            }
        }
    };
    let n = ary_ref(s).len();
    let changed = j != i;
    if changed && i <= n {
        // move the unvisited tail [i..n) down to j, then cut
        for k in i..n {
            let x = ary_ref(s)[k];
            ary_set(s, j + (k - i), x);
        }
        ary(s).truncate(j + (n - i));
    }
    res?;
    Ok(changed)
}
fn a_select_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "select!", &[]);
    Ok(if filter_in_place(th, s, b, true)? { s } else { Value::NIL })
}
fn a_keep_if(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "keep_if", &[]);
    filter_in_place(th, s, b, true)?;
    Ok(s)
}
fn a_reject_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "reject!", &[]);
    Ok(if filter_in_place(th, s, b, false)? { s } else { Value::NIL })
}
fn a_delete_if(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "delete_if", &[]);
    filter_in_place(th, s, b, false)?;
    Ok(s)
}
fn a_delete(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let mut found = Value::UNDEF;
    let mut keep = Vec::new();
    for v in ary(s).clone() {
        if rb_eq(th, v, a[0])? {
            found = v;
        } else {
            keep.push(v);
        }
    }
    // compat11: a frozen Array raises only when something would be deleted
    if !found.is_undef() {
        modify(th, s)?;
        ary_replace(s, keep);
    }
    if found.is_undef() {
        return if b.truthy() { yield1(th, b, a[0]) } else { Ok(Value::NIL) };
    }
    Ok(found)
}
fn a_delete_at(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let i = expect_int(th, a[0])?;
    Ok(match norm_index(i, len(s)) {
        Some(k) if k < len(s) => ary(s).remove(k),
        _ => Value::NIL,
    })
}
fn a_slice_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let r = aref_impl(th, s, a)?;
    if r.is_nil() {
        return Ok(r);
    }
    let n = len(s);
    if a.len() == 2 {
        let st = expect_int(th, a[0])?;
        let st = if st < 0 { st + n as i64 } else { st } as usize;
        let l = len(r);
        ary(s).drain(st..st + l);
    } else if is_range(a[0]) {
        if let Some((b, l)) = range_beg_len(th, a[0], n)? {
            ary(s).drain(b..b + l);
        }
    } else {
        let i = expect_int(th, a[0])?;
        if let Some(k) = norm_index(i, n) {
            ary(s).remove(k);
        }
    }
    Ok(r)
}
fn a_index(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    if a.is_empty() && b.is_nil() {
        return enum_for(th, s, "index", a);
    }
    let mut i = 0;
    while let Some(v) = get(s, i) {
        let hit = if a.is_empty() { yield1(th, b, v)?.truthy() } else { rb_eq(th, v, a[0])? };
        if hit {
            return Ok(usz(i));
        }
        i += 1;
    }
    Ok(Value::NIL)
}
fn a_rindex(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.is_empty() && b.is_nil() {
        return enum_for(th, s, "rindex", a);
    }
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    let mut i = len(s);
    while i > 0 {
        i -= 1;
        let v = match get(s, i) {
            Some(v) => v,
            None => continue,
        };
        let hit = if a.is_empty() { yield1(th, b, v)?.truthy() } else { rb_eq(th, v, a[0])? };
        if hit {
            return Ok(usz(i));
        }
    }
    Ok(Value::NIL)
}
fn a_include(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut i = 0;
    while let Some(v) = get(s, i) {
        if rb_eq(th, v, a[0])? {
            return Ok(Value::TRUE);
        }
        i += 1;
    }
    Ok(Value::FALSE)
}
/// Appends `src` (encoding `e`) to the join buffer, negotiating encodings like
/// rb_str_buf_append (Encoding::CompatibilityError when incompatible).
fn join_push(th: &mut Thread, out: &mut Vec<u8>, enc: &mut Option<u64>, src: &[u8], e: u64) -> R<()> {
    let ne = match *enc {
        None => e,
        Some(cur) => match crate::string::enc_compat_bytes(cur, out, e, src) {
            Some(x) => x,
            None => return Err(crate::string::compat_error(th, cur, e)),
        },
    };
    *enc = Some(ne);
    out.extend_from_slice(src);
    Ok(())
}
fn join_into(th: &mut Thread, s: Value, sep: Value, out: &mut Vec<u8>, enc: &mut Option<u64>) -> R<()> {
    if in_inspect(s) {
        return Err(th.arg_error("recursive array join"));
    }
    INSPECTING.with(|x| x.borrow_mut().push(s.0));
    let r = (|| {
        let mut i = 0;
        while let Some(v) = get(s, i) {
            if i > 0 && is_string(sep) {
                let b = rstr(sep).s.clone();
                join_push(th, out, enc, &b, str_enc(sep))?;
            }
            if is_string(v) {
                let b = rstr(v).s.clone();
                join_push(th, out, enc, &b, str_enc(v))?;
            } else if is_array(v) {
                join_into(th, v, sep, out, enc)?;
            } else if let Some(st) = if v.is_heap() && !is_symbol(v) { call_opt(th, v, sym::TO_STR, &[])?.filter(|x| is_string(*x)) } else { None } {
                let b = rstr(st).s.clone();
                join_push(th, out, enc, &b, str_enc(st))?;
            } else if let Some(x) = if v.is_heap() { check_ary(th, v)? } else { None } {
                join_into(th, x, sep, out, enc)?;
            } else {
                let st = to_s(th, v)?;
                let b = rstr(st).s.clone();
                join_push(th, out, enc, &b, str_enc(st))?;
            }
            i += 1;
        }
        Ok(())
    })();
    INSPECTING.with(|x| x.borrow_mut().pop());
    r
}
fn a_join(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if len(s) == 0 {
        return Ok(str_from_vec(Vec::new(), ENC_ASCII));
    }
    let sep = match a.first() {
        Some(v) if !v.is_nil() => expect_str(th, *v)?,
        _ => {
            let g = gvar_raw("$,");
            if is_string(g) { g } else { Value::NIL }
        }
    };
    let mut out = Vec::new();
    let mut enc = None;
    join_into(th, s, sep, &mut out, &mut enc)?;
    Ok(str_from_vec(out, enc.unwrap_or(ENC_ASCII)))
}
fn a_reverse(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(ary(s).iter().rev().copied().collect()))
}
fn a_reverse_bang(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    ary(s).reverse();
    Ok(s)
}
fn rot(v: &mut [Value], n: i64) {
    if v.is_empty() {
        return;
    }
    let k = n.rem_euclid(v.len() as i64) as usize;
    v.rotate_left(k);
}
fn a_rotate(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = if a.is_empty() { 1 } else { expect_int(th, a[0])? };
    let mut v = ary(s).clone();
    rot(&mut v, n);
    Ok(ary_new(v))
}
fn a_rotate_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let n = if a.is_empty() { 1 } else { expect_int(th, a[0])? };
    rot(ary(s), n);
    Ok(s)
}
pub fn sort_values(th: &mut Thread, v: &mut Vec<Value>, b: Value) -> R<()> {
    if b.truthy() {
        sort_by_fn(th, v, &mut |th, x, y| {
            let r = yield_(th, b, &[x, y])?;
            let i = cmp_to_i(th, r, x, y)?;
            Ok(i.cmp(&0))
        })
    } else {
        if v.iter().all(|x| x.is_fixnum()) {
            v.sort_by_key(|x| x.as_fixnum());
            return Ok(());
        }
        sort_by_fn(th, v, &mut |th, x, y| compare(th, x, y))
    }
}
fn a_sort(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let mut v = ary(s).clone();
    sort_values(th, &mut v, b)?;
    Ok(ary_new(v))
}
fn a_sort_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    modify(th, s)?;
    let mut v = ary(s).clone();
    sort_values(th, &mut v, b)?;
    ary_replace(s, v);
    Ok(s)
}
fn a_sort_by_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "sort_by!", &[]);
    modify(th, s)?;
    let r = crate::enumerable::sort_by_vec(th, ary(s).clone(), b)?;
    ary_replace(s, r);
    Ok(s)
}
fn a_compact(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if ary_is_sparse(s) {
        return Ok(ary_new(sparse_entries(s).into_iter().map(|e| e.1).filter(|x| !x.is_nil()).collect()));
    }
    Ok(ary_new(ary(s).iter().copied().filter(|x| !x.is_nil()).collect()))
}
fn a_compact_bang(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let n = len(s);
    ary(s).retain(|x| !x.is_nil());
    Ok(if len(s) == n { Value::NIL } else { s })
}
/// rb_check_array_type with CRuby's rb_check_funcall rules: a redefined respond_to? is
/// asked first; without a to_ary method a user method_missing is tried (NoMethodError from
/// it = no conversion) (compat7: core/array/flatten_spec).
fn check_ary_funcall(th: &mut Thread, x: Value) -> R<Option<Value>> {
    let k = class_of(x);
    let rt = intern("respond_to?");
    let my_rt = find_method(k, rt);
    if my_rt.is_some() && my_rt != find_method(vm().c.object, rt) && !call(th, x, rt, &[sym::TO_ARY, Value::TRUE])?.truthy() {
        return Ok(None);
    }
    if find_method(k, sym::TO_ARY).is_some() {
        return check_ary(th, x);
    }
    let rtm = intern("respond_to_missing?");
    let my_rtm = find_method(k, rtm);
    let conv = |th: &mut Thread, a: Value| -> R<Option<Value>> {
        if is_array(a) {
            Ok(Some(a))
        } else if a.is_nil() {
            Ok(None)
        } else {
            let c = class_name(obj_class(x));
            Err(th.type_error(format!("can't convert {} to Array ({}#to_ary gives {})", c, c, class_name(obj_class(a)))))
        }
    };
    if my_rtm.is_some() && my_rtm != find_method(vm().c.object, rtm) {
        // respond_to_missing? decides; when true the call goes through (errors propagate)
        if !call(th, x, rtm, &[sym::TO_ARY, Value::TRUE])?.truthy() {
            return Ok(None);
        }
        let a = call(th, x, sym::TO_ARY, &[])?;
        return conv(th, a);
    }
    let mm = intern("method_missing");
    let my_mm = find_method(k, mm);
    if my_mm.is_none() || my_mm == find_method(vm().c.basic_object, mm) {
        return Ok(None);
    }
    match call(th, x, mm, &[sym::TO_ARY]) {
        Ok(a) => conv(th, a),
        Err(e) => {
            let p = th.head.pending;
            if is_exception(p) && call_str(th, p, "is_a?", &[vm().c.no_method_error])?.truthy() {
                th.clear_pending();
                return Ok(None);
            }
            Err(e)
        }
    }
}
fn flatten_into(th: &mut Thread, v: &[Value], depth: i64, out: &mut Vec<Value>, stack: &mut Vec<u64>) -> R<bool> {
    let mut changed = false;
    for &x in v {
        let sub = if depth != 0 { if is_array(x) { Some(x) } else if x.is_heap() { check_ary_funcall(th, x)? } else { None } } else { None };
        match sub {
            Some(a) => {
                if stack.contains(&a.0) {
                    return Err(th.arg_error("tried to flatten recursive array"));
                }
                stack.push(a.0);
                flatten_into(th, &ary(a).clone(), depth - 1, out, stack)?;
                stack.pop();
                changed = true;
            }
            None => out.push(x),
        }
    }
    Ok(changed)
}
fn a_flatten(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let d = if a.is_empty() || a[0].is_nil() { -1 } else { expect_int(th, a[0])? };
    let mut out = Vec::new();
    flatten_into(th, &ary(s).clone(), d, &mut out, &mut vec![s.0])?;
    Ok(ary_new(out))
}
fn a_flatten_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let d = if a.is_empty() || a[0].is_nil() { -1 } else { expect_int(th, a[0])? };
    let mut out = Vec::new();
    let ch = flatten_into(th, &ary(s).clone(), d, &mut out, &mut vec![s.0])?;
    ary_replace(s, out);
    Ok(if ch { s } else { Value::NIL })
}
/// compat12: uniq with a block reads self live (a block growing the array is seen)
fn uniq_live(th: &mut Thread, s: Value, b: Value) -> R<Vec<Value>> {
    if !b.truthy() {
        return uniq_vec(th, &ary(s).clone(), b);
    }
    let h = hash_new();
    let _g = root_scope();
    root(h);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(x) = get(s, i) {
        let k = yield1(th, b, x)?;
        if hash_get(th, h, k)?.is_none() {
            ary_hash_add(th, h, k)?;
            out.push(x);
        }
        i += 1;
    }
    Ok(out)
}
fn a_uniq(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    Ok(ary_new(uniq_live(th, s, b)?))
}
fn a_uniq_bang(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    modify(th, s)?;
    let u = uniq_live(th, s, b)?;
    let changed = u.len() != len(s);
    ary_replace(s, u);
    Ok(if changed { s } else { Value::NIL })
}
fn a_to_h(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let h = hash_new();
    let mut i = 0;
    while let Some(v) = get(s, i) {
        let pair = if b.truthy() { yield1(th, b, v)? } else { v };
        let p = match check_ary(th, pair)? {
            Some(p) => p,
            None => return Err(th.type_error(format!("wrong element type {} at {} (expected array)", class_name(obj_class(pair)), i))),
        };
        if len(p) != 2 {
            return Err(th.arg_error(format!("wrong array length at {} (expected 2, was {})", i, len(p))));
        }
        hash_set(th, h, ary(p)[0], ary(p)[1])?;
        i += 1;
    }
    Ok(h)
}
fn a_clear(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    ary(s).clear();
    Ok(s)
}
fn a_replace(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let o = expect_ary(th, a[0])?;
    // yj8: no Rust Vec snapshot (set_slice copies once; it snapshots by
    // itself when it must grow), nothing to do when the contents are
    // already the same (dup: obj_copy copied them, then initialize_copy)
    // (yj10: a COW dup shares the source's elements: same pointer, no compare)
    let (x, y) = (ary_ref(s).as_slice(), ary_ref(o).as_slice());
    if s == o || (x.as_ptr() == y.as_ptr() && x.len() == y.len()) || x == y {
        return Ok(s);
    }
    rary(s).v.set_slice(ary_ref(o).as_slice());
    Ok(s)
}
fn a_fill(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if b.truthy() { check_args(th, a, 0, 2)?; } else { check_args(th, a, 1, 3)?; }
    modify(th, s)?;
    let (val, rest) = if b.truthy() { (Value::NIL, a) } else { (arg(a, 0), if a.is_empty() { a } else { &a[1..] }) };
    let n = len(s);
    let (st, l) = if rest.is_empty() {
        (0, n)
    } else if is_range(rest[0]) && rest.len() == 1 {
        // rb_range_beg_len(..., err = 1): the end is not clamped to the array size
        let r = rrange(rest[0]);
        let (rb, re_, ex) = (r.beg, r.end, r.excl);
        let mut b0 = if rb.is_nil() { 0 } else { expect_int(th, rb)? };
        let mut e0 = if re_.is_nil() { n as i64 } else { expect_int(th, re_)? };
        let excl = ex && !re_.is_nil();
        if b0 < 0 {
            b0 += n as i64;
            if b0 < 0 {
                let ins = inspect_str(th, rest[0])?;
                return Err(th.range_error(format!("{} out of range", ins)));
            }
        }
        if e0 < 0 {
            e0 += n as i64;
        }
        if !excl && !re_.is_nil() {
            e0 += 1;
        }
        (b0 as usize, (e0 - b0).max(0) as usize)
    } else {
        let st = if rest[0].is_nil() { 0 } else { expect_int(th, rest[0])? };
        let st = if st < 0 { (st + n as i64).max(0) } else { st } as usize;
        let l = if rest.len() > 1 && !rest[1].is_nil() { expect_int(th, rest[1])?.max(0) as usize } else { n.saturating_sub(st) };
        (st, l)
    };
    if l == 0 {
        return Ok(s);
    }
    if ary(s).len() < st + l {
        match st.checked_add(l) {
            Some(t) => check_ary_size(th, t as u64)?,
            None => return Err(th.arg_error("argument too big")),
        }
        ary(s).resize(st + l, Value::NIL);
    }
    for i in st..st + l {
        let v = if b.truthy() { yield1(th, b, usz(i))? } else { val };
        ary(s)[i] = v;
        wb(s, v);
    }
    Ok(s)
}
fn a_values_at(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    for &i in a {
        if is_range(i) {
            let n = len(s);
            if let Some((b, l)) = range_beg_len(th, i, n)? {
                for k in b..b + l {
                    ary_push(out, get(s, k).unwrap_or(Value::NIL));
                }
                let r = rrange(i);
                if !r.end.is_nil() {
                    let e = expect_int(th, r.end)? + if r.excl { 0 } else { 1 };
                    for _ in (b + l) as i64..e {
                        ary_push(out, Value::NIL);
                    }
                }
            } else {
                // compat12: a range starting past the end still yields nils (CRuby err=1)
                let r = rrange(i);
                if is_integer(r.beg) {
                    let bg = expect_int(th, r.beg)?;
                    if bg > n as i64 {
                        let mut e = if r.end.is_nil() { n as i64 } else { expect_int(th, r.end)? };
                        if e < 0 {
                            e += n as i64;
                        }
                        if !r.excl && !r.end.is_nil() {
                            e += 1;
                        }
                        for _ in bg..e {
                            ary_push(out, Value::NIL);
                        }
                    }
                }
            }
            continue;
        }
        let k = expect_int(th, i)?;
        ary_push(out, norm_index(k, len(s)).and_then(|k| get(s, k)).unwrap_or(Value::NIL));
    }
    Ok(out)
}
fn a_assoc(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for v in ary(s).clone() {
        // compat11: elements are converted with to_ary (rb_check_array_type)
        let Some(v) = check_ary(th, v)? else { continue };
        if len(v) > 0 && rb_eq(th, ary(v)[0], a[0])? {
            return Ok(v);
        }
    }
    Ok(Value::NIL)
}
fn a_rassoc(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for v in ary(s).clone() {
        // compat11: elements are converted with to_ary (rb_check_array_type)
        let Some(v) = check_ary(th, v)? else { continue };
        if len(v) > 1 && rb_eq(th, ary(v)[1], a[0])? {
            return Ok(v);
        }
    }
    Ok(Value::NIL)
}
pub fn dig(th: &mut Thread, s: Value, a: &[Value]) -> R {
    if a.is_empty() {
        return Err(th.arg_error(jdruby_runtime::exc::arity_msg(0, 1, -1)));
    }
    let v = call(th, s, sym::AREF, &a[..1])?;
    if a.len() == 1 || v.is_nil() {
        return Ok(v);
    }
    if !respond_to(v, intern("dig"), true) {
        return Err(th.type_error(format!("{} does not have #dig method", class_name(obj_class(v)))));
    }
    call(th, v, intern("dig"), &a[1..])
}
fn rand_gen(th: &mut Thread, a: &[Value]) -> R<(Vec<Value>, Value)> {
    let (a, kw) = kwargs(th, a);
    let g = kw_get(th, kw, "random")?.unwrap_or(Value::NIL);
    Ok((a, g))
}
fn upto(th: &mut Thread, g: Value, max: usize) -> R<usize> {
    Ok(crate::random::ulong_limited(th, g, max as u64 - 1)? as usize)
}
fn a_sample(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, g) = rand_gen(th, a)?;
    let len = ary_ref(s).len();
    if a.is_empty() {
        if len == 0 {
            return Ok(Value::NIL);
        }
        let i = upto(th, g, len)?;
        return Ok(ary_ref(s).get(i).copied().unwrap_or(Value::NIL));
    }
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative sample number"));
    }
    let n = (n as usize).min(len);
    let v = ary_ref(s).clone();
    let idx: Vec<usize> = match n {
        0 => vec![],
        1 => vec![upto(th, g, len)?],
        2 => {
            let i = upto(th, g, len)?;
            let mut j = upto(th, g, len - 1)?;
            if j >= i {
                j += 1;
            }
            vec![i, j]
        }
        3 => {
            let i = upto(th, g, len)?;
            let mut j = upto(th, g, len - 1)?;
            let mut k = upto(th, g, len - 2)?;
            let (mut l, mut gg) = (j, i);
            if j >= i {
                l = i;
                j += 1;
                gg = j;
            }
            if k >= l {
                k += 1;
                if k >= gg {
                    k += 1;
                }
            }
            vec![i, j, k]
        }
        _ if n <= 10 => {
            let mut rnds = Vec::with_capacity(n);
            for i in 0..n {
                rnds.push(upto(th, g, len - i)?);
            }
            let mut sorted: Vec<usize> = vec![rnds[0]];
            let mut idx = vec![rnds[0]];
            for &r in rnds.iter().skip(1) {
                let mut k = r;
                let mut j = 0;
                while j < sorted.len() {
                    if k < sorted[j] {
                        break;
                    }
                    k += 1;
                    j += 1;
                }
                sorted.insert(j, k);
                idx.push(k);
            }
            idx
        }
        _ => {
            let mut p: Vec<usize> = (0..len).collect();
            for i in 0..n {
                let j = upto(th, g, len - i)? + i;
                p.swap(i, j);
            }
            p.truncate(n);
            p
        }
    };
    Ok(ary_new(idx.into_iter().map(|i| v[i]).collect()))
}
fn shuffle_in(th: &mut Thread, s: Value, g: Value) -> R<()> {
    let len = ary_ref(s).len();
    let mut i = len;
    while i > 0 {
        let j = upto(th, g, i)?;
        i -= 1;
        if ary_ref(s).len() != len {
            return Err(th.raise(vm().c.runtime_error, "modified during shuffle"));
        }
        ary(s).swap(i, j);
    }
    Ok(())
}
fn a_shuffle(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, g) = rand_gen(th, a)?;
    check_args(th, &a, 0, 0)?;
    let o = ary_new(ary_ref(s).clone());
    shuffle_in(th, o, g)?;
    Ok(o)
}
fn a_shuffle_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let (a, g) = rand_gen(th, a)?;
    check_args(th, &a, 0, 0)?;
    shuffle_in(th, s, g)?;
    Ok(s)
}
fn a_take(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("attempt to take negative size"));
    }
    Ok(sub(s, 0, (n as usize).min(len(s))))
}
fn a_drop(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("attempt to drop negative size"));
    }
    let k = (n as usize).min(len(s));
    Ok(sub(s, k, len(s) - k))
}
fn a_zip(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let mut others = Vec::new();
    for &o in a {
        let o = match check_ary(th, o)? {
            Some(x) => x,
            None => {
                if !respond_to(o, sym::EACH, true) {
                    return Err(th.type_error(format!("wrong argument type {} (must respond to :each)", class_name(obj_class(o)))));
                }
                // take only as many as needed (others may be infinite)
                let n = ary_ref(s).len();
                let st = ary_new(vec![]);
                if n > 0 {
                    crate::enumerable::each_val(th, o, &mut |th, v| { ary_push(st, v); if ary_ref(st).len() >= n { return Err(iter_break(th, Value::NIL)); } Ok(()) })?;
                }
                st
            }
        };
        others.push(ary(o).clone());
    }
    let out = ary_new(vec![]);
    for (i, &x) in ary(s).clone().iter().enumerate() {
        let mut row = vec![x];
        for o in &others {
            row.push(o.get(i).copied().unwrap_or(Value::NIL));
        }
        let r = ary_new(row);
        if b.truthy() {
            yield1(th, b, r)?;
        } else {
            ary_push(out, r);
        }
    }
    Ok(if b.truthy() { Value::NIL } else { out })
}
fn a_product(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let mut arrs = vec![s];
    for &o in a {
        arrs.push(expect_ary(th, o)?);
    }
    let mut total: usize = 1;
    for &x in &arrs {
        total = match total.checked_mul(len(x)) {
            Some(t) if t <= (isize::MAX as usize) / 8 => t,
            _ => return Err(th.range_error("too big to product")),
        };
    }
    let out = if b.is_nil() { Some(ary_new(Vec::with_capacity(total.min(1 << 20)))) } else { None };
    if total > 0 {
        let mut idx = vec![0usize; arrs.len()];
        'outer: loop {
            let mut tuple = Vec::with_capacity(arrs.len());
            for (k, &x) in arrs.iter().enumerate() {
                match get(x, idx[k]) {
                    Some(v) => tuple.push(v),
                    None => break 'outer,
                }
            }
            let t = ary_new(tuple);
            match out {
                Some(o) => ary_push(o, t),
                None => { yield1(th, b, t)?; }
            }
            let mut k = arrs.len();
            loop {
                if k == 0 {
                    break 'outer;
                }
                k -= 1;
                idx[k] += 1;
                if idx[k] < len(arrs[k]) {
                    break;
                }
                idx[k] = 0;
            }
        }
    }
    Ok(out.unwrap_or(s))
}
fn a_transpose(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let rows: Vec<Value> = ary(s).clone();
    if rows.is_empty() {
        return Ok(ary_new(vec![]));
    }
    let mut rv = Vec::new();
    for r in rows {
        rv.push(ary(expect_ary(th, r)?).clone());
    }
    let w = rv[0].len();
    for (i, r) in rv.iter().enumerate() {
        if r.len() != w {
            return Err(th.index_error(format!("element size differs ({} should be {})", r.len(), w)));
        }
        let _ = i;
    }
    let out = ary_new(vec![]);
    for c in 0..w {
        ary_push(out, ary_new(rv.iter().map(|r| r[c]).collect()));
    }
    Ok(out)
}
fn combos(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    if k > n {
        return out;
    }
    let mut idx: Vec<usize> = (0..k).collect();
    loop {
        out.push(idx.clone());
        let mut i = k;
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if idx[i] != i + n - k {
                break;
            }
            if i == 0 && idx[0] == n - k {
                return out;
            }
        }
        idx[i] += 1;
        for j in i + 1..k {
            idx[j] = idx[j - 1] + 1;
        }
    }
}
fn perms(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    fn rec(n: usize, k: usize, cur: &mut Vec<usize>, used: &mut Vec<bool>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in 0..n {
            if !used[i] {
                used[i] = true;
                cur.push(i);
                rec(n, k, cur, used, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    if k <= n {
        rec(n, k, &mut vec![], &mut vec![false; n], &mut out);
    }
    out
}
fn a_combination(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let k = expect_int(th, a[0])?;
    let v = ary(s).clone();
    let list = if k < 0 { vec![] } else if k == 0 { vec![vec![]] } else { combos(v.len(), k as usize) };
    emit_index_lists(th, s, &v, list, b, "combination", a)
}
fn a_permutation(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let v = ary(s).clone();
    let k = if a.is_empty() { v.len() as i64 } else { expect_int(th, a[0])? };
    let list = if k < 0 { vec![] } else { perms(v.len(), k as usize) };
    emit_index_lists(th, s, &v, list, b, "permutation", a)
}
/// All length-k index lists over 0..n, in lexicographic order; `nondecr` keeps only
/// non-decreasing ones (repeated_combination), otherwise all (repeated_permutation).
fn repeated_lists(n: usize, k: usize, nondecr: bool) -> Vec<Vec<usize>> {
    let mut out = vec![];
    if k == 0 {
        return vec![vec![]];
    }
    if n == 0 {
        return out;
    }
    let mut cur = vec![0usize; k];
    loop {
        out.push(cur.clone());
        let mut i = k;
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if cur[i] + 1 < n {
                cur[i] += 1;
                let v = if nondecr { cur[i] } else { 0 };
                for x in cur.iter_mut().skip(i + 1) {
                    *x = v;
                }
                break;
            }
        }
    }
}
fn a_repeated(th: &mut Thread, s: Value, a: &[Value], b: Value, comb: bool) -> R {
    let k = expect_int(th, a[0])?;
    let v = ary(s).clone();
    let list = if k < 0 { vec![] } else { repeated_lists(v.len(), k as usize, comb) };
    emit_index_lists(th, s, &v, list, b, if comb { "repeated_combination" } else { "repeated_permutation" }, a)
}
fn a_rfind(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "rfind", a);
    let mut i = len(s);
    while i > 0 {
        i -= 1;
        if let Some(x) = get(s, i) {
            if yield1(th, b, x)?.truthy() {
                return Ok(x);
            }
        }
        i = i.min(len(s));
    }
    match a.first() {
        Some(&f) if !f.is_nil() => call(th, f, intern("call"), &[]),
        _ => Ok(Value::NIL),
    }
}
fn emit_index_lists(th: &mut Thread, s: Value, v: &[Value], list: Vec<Vec<usize>>, b: Value, name: &str, a: &[Value]) -> R {
    if b.is_nil() {
        // compat12: the enumerator re-runs the method on the array as it is when
        // iterated (CRuby), not a snapshot taken now
        // (size too: counted on the array as it is when #size is called)
        let _ = list;
        let st = ary_new(vec![s, intern(name), ary_new(a.to_vec())]);
        let _g = root_scope();
        root(st);
        let size = native_proc(
            |th, p, _, _| {
                let st = rproc(p).extra;
                let (s, m, args) = (ary_ref(st)[0], ary_ref(st)[1], ary_ref(ary_ref(st)[2]).to_vec());
                let mut n = 0i64;
                with_block(th, &mut |_, _| { n += 1; Ok(Value::NIL) }, |th, blk| call_blk(th, s, m, &args, blk))?;
                Ok(Value::fixnum(n))
            },
            st,
            0,
            true,
        );
        root(size);
        return crate::enumerator::make_enum(th, s, intern(name), a.to_vec(), size);
    }
    for l in list {
        let x = ary_new(l.iter().map(|&i| v[i]).collect());
        yield1(th, b, x)?;
    }
    Ok(s)
}
fn a_cycle(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "cycle", a);
    // nil/no argument: forever; n <= 0: nothing (a negative n used to loop forever)
    let n = if a.is_empty() || a[0].is_nil() { None } else { Some(expect_int(th, a[0])?) };
    let mut k = 0;
    while n.is_none_or(|n| k < n) {
        if len(s) == 0 {
            break;
        }
        let mut i = 0;
        while let Some(v) = get(s, i) {
            yield1(th, b, v)?;
            i += 1;
        }
        k += 1;
    }
    Ok(Value::NIL)
}
fn a_bsearch(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "bsearch", &[]);
    let v = ary(s).clone();
    let (mut lo, mut hi) = (0usize, v.len());
    let mut found = Value::NIL;
    while lo < hi {
        let mid = (lo + hi) / 2;
        let r = yield1(th, b, v[mid])?;
        if r == Value::TRUE {
            found = v[mid];
            hi = mid;
        } else if r == Value::FALSE || r.is_nil() {
            lo = mid + 1;
        } else if r.is_fixnum() || is_float(r) {
            let x = num_to_f64(r).unwrap();
            if x == 0.0 {
                return Ok(v[mid]);
            }
            if x < 0.0 { hi = mid } else { lo = mid + 1 }
        } else {
            return Err(th.type_error(format!("wrong argument type {} (must be numeric, true, false or nil)", class_name(obj_class(r)))));
        }
    }
    Ok(found)
}
/// One Kahan-Babuska step with CRuby's NaN/Infinity rules (ary_add_one / float sum):
/// [Float::INFINITY, 0].sum must be Infinity, not NaN.
fn kb_add(sum: &mut f64, c: &mut f64, x: f64) {
    if sum.is_nan() {
        return;
    }
    if x.is_nan() {
        *sum = x;
        return;
    }
    if x.is_infinite() {
        *sum = if sum.is_infinite() && sum.is_sign_negative() != x.is_sign_negative() { f64::NAN } else { x };
        return;
    }
    if sum.is_infinite() {
        return;
    }
    let t = *sum + x;
    if sum.abs() >= x.abs() { *c += (*sum - t) + x } else { *c += (x - t) + *sum }
    *sum = t;
}
fn a_sum(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // yj11 packed strategies: one pass without per-element type dispatch
    // (same arithmetic as the generic loop below)
    if a.is_empty() && !b.truthy() && !ary_ref(s).is_empty() {
        let v = ary_ref(s);
        let p = v.packed();
        if p & jdruby_runtime::buf::ARY_PACK_FIX != 0 {
            let t: i128 = v.iter().map(|x| x.as_fixnum() as i128).sum();
            return Ok(int_from_i128(t));
        }
        if p & jdruby_runtime::buf::ARY_PACK_FLO != 0 {
            let (mut sum, mut c) = (0.0f64, 0.0f64);
            for x in v.iter() {
                kb_add(&mut sum, &mut c, x.as_flonum());
            }
            return Ok(float_new(sum + c));
        }
    }
    let mut acc = if a.is_empty() { Value::fixnum(0) } else { a[0] };
    let mut fsum: Option<(f64, f64)> = None;
    let mut i = 0;
    while let Some(v) = get(s, i) {
        let v = if b.truthy() { yield1(th, b, v)? } else { v };
        i += 1;
        if let Some((sum, c)) = fsum.as_mut() {
            if let Some(x) = num_to_f64(v) {
                // Kahan-Babuska summation like CRuby
                kb_add(sum, c, x);
                continue;
            }
            acc = float_new(*sum + *c);
            fsum = None;
        }
        if is_float(v) && (acc.is_fixnum() || is_float(acc) || is_bignum(acc)) {
            fsum = Some((num_to_f64(acc).unwrap(), 0.0));
            let (sum, c) = fsum.as_mut().unwrap();
            let x = float_val(v);
            kb_add(sum, c, x);
            continue;
        }
        acc = if acc.is_fixnum() && v.is_fixnum() { int_from_i128(acc.as_fixnum() as i128 + v.as_fixnum() as i128) } else { call(th, acc, sym::PLUS, &[v])? };
    }
    if let Some((sum, c)) = fsum {
        return Ok(float_new(sum + c));
    }
    Ok(acc)
}
fn a_minmax_simple(th: &mut Thread, s: Value, a: &[Value], b: Value, want_max: bool) -> R {
    if !a.is_empty() || b.truthy() {
        let name = if want_max { "max" } else { "min" };
        let m = find_method(vm().c.enumerable, intern(name)).unwrap();
        return invoke(th, s, m, a, b, false);
    }
    // yj12: packed fixnum Array: same result as the compare() loop below
    // (which orders two fixnums numerically without dispatch), one pass
    {
        let v = ary_ref(s);
        if !v.is_empty() && v.packed() & jdruby_runtime::buf::ARY_PACK_FIX != 0 {
            let mut best = v[0];
            for &x in v.iter() {
                let (xi, bi) = (x.as_fixnum(), best.as_fixnum());
                if want_max && xi > bi || !want_max && xi < bi {
                    best = x;
                }
            }
            return Ok(best);
        }
    }
    let mut best = Value::UNDEF;
    let mut i = 0;
    while let Some(v) = get(s, i) {
        if best.is_undef() {
            best = v;
        } else {
            let o = compare(th, v, best)?;
            if want_max && o.is_gt() || !want_max && o.is_lt() {
                best = v;
            }
        }
        i += 1;
    }
    Ok(if best.is_undef() { Value::NIL } else { best })
}
fn a_count(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !a.is_empty() && b.truthy() {
        crate::kernel::warn_at_caller(th, "given block not used", false)?;
    }
    if a.is_empty() && b.is_nil() {
        return Ok(usz(len(s)));
    }
    let mut n = 0;
    let mut i = 0;
    if !a.is_empty() && a[0].is_nil() && ary_is_sparse(s) {
        // ax1 `count(nil)`: the unset elements are nil; the set ones compare
        let es = sparse_entries(s);
        let total = len(s);
        let mut set = 0;
        for (_, v) in es {
            if !v.is_nil() {
                set += 1;
                if rb_eq(th, v, Value::NIL)? {
                    n += 1;
                }
            }
        }
        return Ok(usz(total - set + n));
    }
    while let Some(v) = get(s, i) {
        let hit = if a.is_empty() { yield1(th, b, v)?.truthy() } else { rb_eq(th, v, a[0])? };
        if hit {
            n += 1;
        }
        i += 1;
    }
    Ok(usz(n))
}
fn a_dig(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    dig(th, s, a)
}

pub fn init() {
    let c = &vm().c;
    let ac = c.array;
    include_module(main_thread(), ac, c.enumerable).ok();
    cdata(ac).alloc = Some(a_alloc);
    def_private(ac, "initialize", -1, a_init);
    def_private(ac, "initialize_copy", 1, a_replace);
    def_s(ac, "[]", -1, a_s_aref);
    def_s(ac, "try_convert", 1, |th, _, a, _| Ok(check_ary(th, a[0])?.unwrap_or(Value::NIL)));
    for (n, ar, f) in [
        ("inspect", 0, a_inspect as RFn),
        ("to_s", 0, a_inspect),
        ("[]", -1, a_aref),
        ("slice", -1, a_aref),
        ("[]=", -1, a_aset),
        ("at", 1, |th: &mut Thread, s: Value, a: &[Value], _b: Value| { let i = expect_int(th, a[0])?; Ok(norm_index(i, len(s)).and_then(|k| get(s, k)).unwrap_or(Value::NIL)) }),
        ("fetch", -1, a_fetch),
        ("fetch_values", -1, |th: &mut Thread, s: Value, a: &[Value], b: Value| {
            // Ruby 3.4 array.rb: indexes.map! { |i| fetch(i, &block) }
            let _g = root_scope();
            let out = root(ary_new(vec![]));
            for &i in a {
                let v = call_blk(th, s, intern("fetch"), &[i], b)?;
                ary_push(out, v);
            }
            Ok(out)
        }),
        ("first", -1, a_first),
        ("last", -1, a_last),
        ("push", -1, a_push),
        ("append", -1, a_push),
        ("<<", 1, a_lshift),
        ("pop", -1, a_pop),
        ("shift", -1, a_shift),
        ("unshift", -1, a_unshift),
        ("prepend", -1, a_unshift),
        ("insert", -1, a_insert),
        ("concat", -1, a_concat),
        ("+", 1, a_plus),
        ("-", 1, a_minus),
        ("difference", -1, a_minus),
        ("*", 1, a_mul),
        ("&", 1, a_and),
        ("intersection", -1, a_and),
        ("|", 1, a_or),
        ("union", -1, a_or),
        ("intersect?", 1, |th, s, a, b| { let r = a_and(th, s, a, b)?; Ok(bool_v(!ary(r).is_empty())) }),
        ("==", 1, a_eq),
        ("eql?", 1, a_eql),
        ("hash", 0, a_hash),
        ("<=>", 1, a_cmp),
        ("length", 0, |_, s, _, _| Ok(usz(len(s)))),
        ("size", 0, |_, s, _, _| Ok(usz(len(s)))),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(len(s) == 0))),
        ("each", 0, a_each),
        ("each_index", 0, a_each_index),
        ("each_with_index", 0, a_each_with_index),
        ("reverse_each", 0, a_reverse_each),
        ("map", 0, a_map),
        ("collect", 0, a_map),
        ("map!", 0, a_map_bang),
        ("collect!", 0, a_map_bang),
        ("select", 0, a_select),
        ("filter", 0, a_select),
        ("reject", 0, a_reject),
        ("select!", 0, a_select_bang),
        ("filter!", 0, a_select_bang),
        ("keep_if", 0, a_keep_if),
        ("reject!", 0, a_reject_bang),
        ("delete_if", 0, a_delete_if),
        ("delete", 1, a_delete),
        ("delete_at", 1, a_delete_at),
        ("slice!", -1, a_slice_bang),
        ("index", -1, a_index),
        ("find_index", -1, a_index),
        ("rindex", -1, a_rindex),
        ("include?", 1, a_include),
        ("join", -1, a_join),
        ("reverse", 0, a_reverse),
        ("reverse!", 0, a_reverse_bang),
        ("rotate", -1, a_rotate),
        ("rotate!", -1, a_rotate_bang),
        ("sort", 0, a_sort),
        ("sort!", 0, a_sort_bang),
        ("sort_by!", 0, a_sort_by_bang),
        ("compact", 0, a_compact),
        ("compact!", 0, a_compact_bang),
        ("flatten", -1, a_flatten),
        ("flatten!", -1, a_flatten_bang),
        ("uniq", 0, a_uniq),
        ("uniq!", 0, a_uniq_bang),
        ("to_a", 0, |_, s, _, _| Ok(if class_of(s) == vm().c.array { s } else { sub(s, 0, len(s)) })),
        ("deconstruct", 0, |_, s, _, _| Ok(s)),
        ("entries", 0, |_, s, _, _| Ok(sub(s, 0, len(s)))),
        ("to_ary", 0, |_, s, _, _| Ok(s)),
        ("to_h", 0, a_to_h),
        ("clear", 0, a_clear),
        ("replace", 1, a_replace),
        ("fill", -1, a_fill),
        ("values_at", -1, a_values_at),
        ("assoc", 1, a_assoc),
        ("rassoc", 1, a_rassoc),
        ("dig", -1, a_dig),
        ("sample", -1, a_sample),
        ("shuffle", -1, a_shuffle),
        ("shuffle!", -1, a_shuffle_bang),
        ("take", 1, a_take),
        ("drop", 1, a_drop),
        ("zip", -1, a_zip),
        ("product", -1, a_product),
        ("transpose", 0, a_transpose),
        ("combination", 1, a_combination),
        ("permutation", -1, a_permutation),
        ("repeated_combination", 1, |th, s, a, b| a_repeated(th, s, a, b, true)),
        ("repeated_permutation", 1, |th, s, a, b| a_repeated(th, s, a, b, false)),
        ("rfind", -1, a_rfind),
        ("cycle", -1, a_cycle),
        ("bsearch", 0, a_bsearch),
        ("bsearch_index", 0, |th, s, _, b| {
            need_block!(th, b, s, "bsearch_index", &[]);
            let v = ary_ref(s).clone();
            let (mut lo, mut hi) = (0usize, v.len());
            let mut found = Value::NIL;
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = yield1(th, b, v[mid])?;
                if r == Value::TRUE {
                    found = usz(mid);
                    hi = mid;
                } else if r == Value::FALSE || r.is_nil() {
                    lo = mid + 1;
                } else {
                    let x = num_to_f64(r).ok_or_else(|| th.type_error(format!("wrong argument type {} (must be numeric, true, false or nil)", class_name(obj_class(r)))))?;
                    if x == 0.0 {
                        return Ok(usz(mid));
                    }
                    if x < 0.0 { hi = mid } else { lo = mid + 1 }
                }
            }
            Ok(found)
        }),
        ("sum", -1, a_sum),
        ("max", -1, |th, s, a, b| a_minmax_simple(th, s, a, b, true)),
        ("min", -1, |th, s, a, b| a_minmax_simple(th, s, a, b, false)),
        ("count", -1, a_count),
        ("pack", -1, crate::pack::pack),
        ("frozen?", 0, |_, s, _, _| Ok(bool_v(is_frozen(s)))),
    ] {
        def(ac, n, ar, f);
    }
}
