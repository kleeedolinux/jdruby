//! Enumerator, Enumerator::Yielder/Generator, Enumerator::Lazy, ArithmeticSequence.
//! External iteration (`next`) buffers the elements on first use (no fibers yet).
use crate::util::*;
use jdruby_gc::Visitor;
use jdruby_runtime::*;

/// yj9: an obj.rs InlinePayload (no Box/Vec/finalizer); the arguments live
/// in a hidden immutable Value buffer (INT_IVBUF) or are absent (NIL).
pub struct Enum {
    pub recv: Value,
    pub meth: Value,
    args_v: Value,
    pub buffer: Value,
    pub pos: usize,
    pub size: Value,
}
impl Enum {
    pub fn new(recv: Value, meth: Value, args: &[Value], size: Value) -> Enum {
        let args_v = if args.is_empty() {
            Value::NIL
        } else {
            let b = ivbuf_grow(Value::FALSE, args.len());
            for (i, &a) in args.iter().enumerate() {
                unsafe { *ivbuf_slots(b).add(i) = a };
            }
            b
        };
        Enum { recv, meth, args_v, buffer: Value::NIL, pos: 0, size }
    }
    /// The arguments (valid while the Enumerator lives; never modified).
    pub fn args_ref(&self) -> &'static [Value] {
        if self.args_v.is_heap() { unsafe { std::slice::from_raw_parts(ivbuf_slots(self.args_v), ivbuf_len(self.args_v)) } } else { &[] }
    }
    pub fn args(&self) -> Vec<Value> {
        self.args_ref().to_vec()
    }
}
/// dup/clone: same receiver, method, arguments and size, not started.
impl Clone for Enum {
    fn clone(&self) -> Enum {
        Enum { recv: self.recv, meth: self.meth, args_v: self.args_v, buffer: Value::NIL, pos: 0, size: self.size }
    }
}
impl Payload for Enum {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.recv);
        v.visit_slot(&mut self.buffer);
        v.visit_slot(&mut self.size);
        v.visit_slot(&mut self.args_v);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl InlinePayload for Enum {
    const TAG: u8 = 7;
}
pub struct Lazy {
    pub src: Value,
    pub ops: Vec<(u8, Value)>,
}
impl Payload for Lazy {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.src);
        for (_, x) in self.ops.iter_mut() {
            v.visit_slot(x);
        }
    }
}
#[derive(Clone)]
pub struct ArithSeq {
    pub beg: Value,
    pub end: Value,
    pub step: Value,
    pub excl: bool,
    pub from_range: bool,
    pub pct: bool,
    /// compat11: no step argument was given (inspect omits it, as CRuby).
    pub nostep: bool,
}
impl InlinePayload for ArithSeq {
    const TAG: u8 = 8;
    const DUP: bool = false;
}
impl Payload for ArithSeq {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.beg);
        v.visit_slot(&mut self.end);
        v.visit_slot(&mut self.step);
    }
}

fn en(v: Value) -> &'static mut Enum {
    match typed::<Enum>(v) {
        Some(e) => e,
        // not an Enum payload (e.g. a Lazy reaching an inherited Enumerator method):
        // behave as an uninitialized enumerator instead of aborting
        None => Box::leak(Box::new(Enum::new(Value::NIL, Value::NIL, &[], Value::NIL))),
    }
}
pub fn make_enum(_th: &mut Thread, recv: Value, meth: Value, args: Vec<Value>, size: Value) -> R {
    Ok(inline_new(vm().c.enumerator, Kind::Enumerator, Enum::new(recv, meth, &args, size)))
}
pub fn set_buffer(e: Value, a: Value) {
    if let Some(x) = typed::<Enum>(e) {
        x.buffer = a;
    }
}
fn e_each(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    uninit(th, s)?;
    if b.is_nil() && a.is_empty() {
        return Ok(s);
    }
    let e = en(s);
    if b.is_nil() {
        // each(*args) without a block: a new Enumerator with the arguments appended
        let mut args = e.args();
        args.extend_from_slice(a);
        let (r, m, sz) = (e.recv, e.meth, e.size);
        let ne = make_enum(th, r, m, args, sz)?;
        if ivar_get(s, intern("__kw")).truthy() {
            ivar_set_raw(ne, intern("__kw"), Value::TRUE);
        }
        return Ok(ne);
    }
    if e.buffer.truthy() && e.recv.is_nil() {
        let buf = e.buffer;
        for v in ary(buf).clone() {
            yield1(th, b, v)?;
        }
        return Ok(s);
    }
    let mut args = e.args();
    args.extend_from_slice(a);
    let (r, m) = (e.recv, e.meth);
    if e.buffer.truthy() && is_array(e.buffer) && (m == intern("combination") || m == intern("permutation")) {
        for v in ary(e.buffer).clone() {
            yield1(th, b, v)?;
        }
        return Ok(r);
    }
    if ivar_get(s, intern("__kw")).truthy() && a.is_empty() {
        return call_kw(th, r, m, &args, b, true);
    }
    call_blk(th, r, m, &args, b)
}
/// What an internal iteration over `s` calls: its source method, or `s.each` when the
/// arguments end in keywords (enum_for(:m, k: v)), which e_each passes as keywords.
fn iter_src(s: Value) -> (Value, Value, Vec<Value>) {
    if ivar_get(s, intern("__kw")).truthy() {
        return (s, sym::EACH, vec![]);
    }
    let e = en(s);
    (e.recv, e.meth, e.args())
}
fn fill_buffer(th: &mut Thread, s: Value) -> R<Value> {
    let e = en(s);
    if e.buffer.truthy() {
        return Ok(e.buffer);
    }
    let out = ary_new(vec![]);
    let (r, m, args) = iter_src(s);
    let res = iterate(th, r, m, &args, &mut |th, xs| {
        ary_push(out, pack_args(xs));
        if ary(out).len() >= 1_000_000 {
            return Err(iter_break(th, Value::NIL));
        }
        Ok(Value::NIL)
    })?;
    en(s).buffer = out;
    ivar_set_raw(s, intern("__result"), res);
    Ok(out)
}
fn stop_iteration(th: &mut Thread) -> Exc {
    let e = exc_new(vm().c.stop_iteration, "iteration reached an end");
    raise_value(th, e)
}
// External iteration: a coroutine (`__coro`) runs `each` with a block that
// hands every element to `next` via coro_yield. `__peek` = [value] when peeked,
// `__done` = true once the iteration finished (its return value in `__result`).
fn ext_body(th: &mut Thread, s: Value, _arg: Value) -> R {
    if typed::<Lazy>(s).is_some() {
        // a Lazy has its own payload: external iteration walks its #each
        return with_block(th, &mut |th, xs| { set_vals(s, xs); coro_yield(th, pack_args(xs)) }, |th, p| call_blk(th, s, sym::EACH, &[], p));
    }
    let e = en(s);
    let (r, m, args) = (e.recv, e.meth, e.args());
    if e.recv.is_nil() && e.buffer.truthy() {
        let buf = e.buffer;
        for v in ary_ref(buf).to_vec() {
            set_vals(s, &[v]);
            coro_yield(th, v)?;
        }
        return Ok(Value::NIL);
    }
    let kw = ivar_get(s, intern("__kw")).truthy();
    with_block(th, &mut |th, xs| { set_vals(s, xs); coro_yield(th, pack_args(xs)) }, |th, p| call_kw(th, r, m, &args, p, kw))
}
// the raw yielded values of the last external step (next_values / peek_values)
fn set_vals(s: Value, xs: &[Value]) {
    ivar_set_raw(s, intern("__vals"), ary_new(xs.to_vec()));
}
fn take_vals(s: Value, v: Value) -> Value {
    let vs = ivar_get(s, intern("__vals"));
    if is_array(vs) { vs } else { ary_new(vec![v]) }
}
fn e_next_values(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    uninit(th, s)?;
    let pk = ivar_get(s, intern("__peek"));
    if is_array(pk) {
        ivar_set_raw(s, intern("__peek"), Value::NIL);
        let p = ary_ref(pk);
        return Ok(if p.len() > 1 { ary_new(ary_ref(p[1]).to_vec()) } else { ary_new(vec![p[0]]) });
    }
    let v = ext_advance(th, s)?;
    Ok(take_vals(s, v))
}
fn e_peek_values(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let pk = ivar_get(s, intern("__peek"));
    if is_array(pk) {
        let p = ary_ref(pk);
        return Ok(if p.len() > 1 { ary_new(ary_ref(p[1]).to_vec()) } else { ary_new(vec![p[0]]) });
    }
    let v = ext_advance(th, s)?;
    let vs = take_vals(s, v);
    ivar_set_raw(s, intern("__peek"), ary_new(vec![v, vs]));
    Ok(ary_new(ary_ref(vs).to_vec()))
}
fn ext_advance(th: &mut Thread, s: Value) -> R {
    if ivar_get(s, intern("__done")).truthy() {
        let e = exc_new(vm().c.stop_iteration, "iteration reached an end");
        ivar_set_raw(e, sym::IV_RESULT, ivar_get(s, intern("__result")));
        return Err(raise_value(th, e));
    }
    let mut co = ivar_get(s, intern("__coro"));
    let mut fed = Value::NIL;
    if co.is_nil() {
        // a real Fiber, as in CRuby: Fiber.current inside the block is the enumerator's
        let fc = const_get_own(vm().c.object, intern("Fiber")).filter(|v| v.is_heap()).unwrap_or(vm().c.object);
        co = coro_alloc(fc);
        coro_initialize(th, co, ext_body, s)?;
        crate::conc::fiber_inherit_storage(th, co, None)?;
        ivar_set_raw(s, intern("__coro"), co);
    } else {
        // Enumerator#feed: the value the suspended yield returns
        let f = ivar_get(s, intern("__feed"));
        if is_array(f) {
            fed = ary_ref(f)[0];
            ivar_set_raw(s, intern("__feed"), Value::NIL);
        }
    }
    let v = coro_resume(th, co, fed);
    if !coro_alive(co) {
        ivar_set_raw(s, intern("__coro"), Value::NIL);
        // compat12: an exception ends this iteration only; the next #next restarts
        let v = v?;
        ivar_set_raw(s, intern("__done"), Value::TRUE);
        ivar_set_raw(s, intern("__result"), v);
        let e = exc_new(vm().c.stop_iteration, "iteration reached an end");
        ivar_set_raw(e, sym::IV_RESULT, v);
        return Err(raise_value(th, e));
    }
    v
}
fn e_next(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    uninit(th, s)?;
    let pk = ivar_get(s, intern("__peek"));
    if is_array(pk) {
        ivar_set_raw(s, intern("__peek"), Value::NIL);
        return Ok(ary_ref(pk)[0]);
    }
    ext_advance(th, s)
}
fn e_peek(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let pk = ivar_get(s, intern("__peek"));
    if is_array(pk) {
        return Ok(ary_ref(pk)[0]);
    }
    let v = ext_advance(th, s)?;
    let box_ = ary_new(vec![v, take_vals(s, v)]);
    ivar_set_raw(s, intern("__peek"), box_);
    Ok(v)
}
pub fn e_rewind_ext(s: Value) {
    for n in ["__coro", "__peek", "__done", "__result", "__feed", "__vals"] {
        ivar_set_raw(s, intern(n), Value::NIL);
    }
}
fn e_size(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    uninit(th, s)?;
    let e = en(s);
    if ivar_get(s, intern("__size_nil")).truthy() {
        return Ok(Value::NIL);
    }
    if e.size.truthy() {
        // compat12: any size object answering #call is called (enumerator_size)
        if is_proc(e.size) {
            return call_proc(th, e.size, &[], Value::NIL);
        }
        if e.size.is_heap() && !is_integer(e.size) && !is_float(e.size) && respond_to(e.size, intern("call"), true) {
            return call_str(th, e.size, "call", &[]);
        }
        return Ok(e.size);
    }
    let (r, m) = (e.recv, sym_str(e.meth));
    match m {
        "each_char" | "each_codepoint" if is_a(r, vm().c.io) => Ok(Value::NIL),
        // range_enum_reverse_size (3.4+)
        "reverse_each" if is_range(r) => {
            let rg = rrange(r);
            let (b, en_) = (rg.beg, rg.end);
            if is_integer(b) && is_a(en_, vm().c.numeric) {
                return call(th, r, sym::SIZE, &[]);
            }
            if b.is_nil() && is_integer(en_) {
                return Ok(float_new(f64::INFINITY));
            }
            if !b.is_nil() && !en_.is_nil() && !is_a(en_, vm().c.numeric) && respond_to(b, sym::SUCC, false) {
                return Ok(Value::NIL);
            }
            Err(th.type_error(format!("can't iterate from {}", class_name(obj_class(en_)))))
        }
        "each" | "map" | "each_with_index" | "each_with_object" | "with_index" | "with_object" | "minmax_by" | "select" | "reject" | "filter_map" | "flat_map" | "each_entry" | "collect" | "filter" | "sort_by" | "min_by" | "max_by" | "group_by" | "partition" | "each_index" | "reverse_each" | "each_char" | "chars" | "each_codepoint" | "select!" | "filter!" | "reject!" | "keep_if" | "delete_if" | "transform_values" | "transform_values!" | "transform_keys" | "transform_keys!" | "each_pair" | "each_key" | "each_value" | "map!" | "collect!" | "sort_by!" => {
            if is_array(r) || is_hash(r) || is_string(r) {
                return call(th, r, sym::SIZE, &[]);
            }
            if respond_to(r, sym::SIZE, false) {
                return call(th, r, sym::SIZE, &[]);
            }
            Ok(Value::NIL)
        }
        // string.c rb_str_each_byte_size (evaluated lazily: the current bytesize)
        "each_byte" | "bytes" if is_string(r) => Ok(Value::fixnum(rstr(r).s.len() as i64)),
        "permutation" if is_array(r) => {
            let n = ary_ref(r).len() as i64;
            let k = match e.args_ref().first() { None => n, Some(v) if v.is_nil() => n, Some(&v) => expect_int(th, v)? };
            if k < 0 || k > n {
                return Ok(Value::fixnum(0));
            }
            let mut acc = Value::fixnum(1);
            for i in 0..k {
                acc = call(th, acc, intern("*"), &[Value::fixnum(n - i)])?;
            }
            Ok(acc)
        }
        "loop" => Ok(float_new(f64::INFINITY)),
        // rb_ary_repeated_combination_size: binomial(n + k - 1, k)
        "repeated_combination" if is_array(r) => {
            let n = ary_ref(r).len() as i64;
            let k = match e.args_ref().first() { Some(&v) => expect_int(th, v)?, None => return Ok(Value::NIL) };
            if k < 0 {
                return Ok(Value::fixnum(0));
            }
            if k == 0 {
                return Ok(Value::fixnum(1));
            }
            if n == 0 {
                return Ok(Value::fixnum(0));
            }
            let mut acc = Value::fixnum(1);
            for i in 0..k {
                acc = call(th, acc, intern("*"), &[Value::fixnum(n + i)])?;
                acc = call(th, acc, intern("/"), &[Value::fixnum(i + 1)])?;
            }
            Ok(acc)
        }
        "each_grapheme_cluster" if is_string(r) => {
            let g = call_str(th, r, "grapheme_clusters", &[])?;
            call(th, g, sym::SIZE, &[])
        }
        "times" => Ok(if int_is_neg(r) { Value::fixnum(0) } else { r }),
        // Numeric#step with a non-numeric step: CRuby num_step_size compares it with 0
        "step" if is_a(r, vm().c.numeric) && e.args_ref().len() == 2 && !is_a(e.args_ref()[1], vm().c.numeric) => {
            let st = e.args_ref()[1];
            call(th, st, intern(">"), &[Value::fixnum(0)])?;
            Ok(Value::NIL)
        }
        "each_slice" | "each_cons" => {
            let n = match e.args_ref().first() { Some(v) if v.is_fixnum() => v.as_fixnum(), _ => return Ok(Value::NIL) };
            let sz = match call_opt(th, r, sym::SIZE, &[])? { Some(v) if v.is_fixnum() => v.as_fixnum(), _ => return Ok(Value::NIL) };
            Ok(Value::fixnum(if m == "each_slice" { (sz + n - 1) / n } else { (sz - n + 1).max(0) }))
        }
        // enum_cycle_size: nil without #size, 0 for an empty receiver, else size * n / Infinity
        "cycle" => {
            let sz = match call_opt(th, r, sym::SIZE, &[])? { Some(v) => v, None => return Ok(Value::NIL) };
            if sz.is_nil() {
                return Ok(Value::NIL);
            }
            if sz == Value::fixnum(0) {
                return Ok(sz);
            }
            Ok(match e.args_ref().first() {
                Some(&v) if !v.is_nil() => { let n = expect_int(th, v)?.max(0); call_str(th, sz, "*", &[Value::fixnum(n)])? }
                _ => float_new(f64::INFINITY),
            })
        }
        "upto" | "downto" => {
            let mut lim = arg(e.args_ref(), 0);
            if is_integer(r) && is_float(lim) && float_val(lim).is_finite() {
                let f = float_val(lim);
                lim = Value::fixnum(if m == "upto" { f.floor() } else { f.ceil() } as i64);
            }
            if is_integer(r) && !is_integer(lim) && !is_float(lim) {
                // ruby_num_interval_step_size compares: non-numeric ends raise
                call(th, r, sym::GT, &[lim])?;
            }
            if !(r.is_fixnum() && lim.is_fixnum()) { return Ok(Value::NIL); }
            let (x, y) = (r.as_fixnum(), lim.as_fixnum());
            Ok(Value::fixnum(if m == "upto" { (y - x + 1).max(0) } else { (x - y + 1).max(0) }))
        }
        _ => Ok(Value::NIL),
    }
}
fn e_with_index(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let off = if a.is_empty() || a[0].is_nil() { fix(0) } else { expect_integer(th, a[0])? };
    if b.is_nil() {
        let args = if a.is_empty() || a[0].is_nil() { a.to_vec() } else { vec![off] };
        return make_enum(th, s, intern("with_index"), args, Value::NIL);
    }
    // Some sources, e.g. Enumerable#chunk, retain the indexing block
    // for a later iteration. Its counter must outlive this call.
    let indexed = native_proc(
        |th, p, xs, _| {
            let state = rproc(p).extra;
            let (block, i) = (ary_ref(state)[0], ary_ref(state)[1]);
            ary_set(state, 1, int_binop(th, IntOp::Add, i, fix(1))?);
            yield_(th, block, &[pack_args(xs), i])
        },
        ary_new(vec![b, off]),
        -1,
        false,
    );
    let (r, m, args) = iter_src(s);
    call_blk(th, r, m, &args, indexed)
}
fn e_with_object(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "with_object", a);
    let memo = a[0];
    let (r, m, args) = iter_src(s);
    iterate(th, r, m, &args, &mut |th, xs| yield_(th, b, &[pack_args(xs), memo]))?;
    Ok(memo)
}
fn e_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let e = en(s);
    if e.meth.is_nil() {
        return Ok(str_from(format!("#<{}: uninitialized>", class_name(obj_class(s)))));
    }
    let (r, m, args) = (e.recv, e.meth, e.args());
    if is_kind(r, Kind::Object) && obj_class(r) == generator_class() {
        return Ok(str_from(format!("#<Enumerator: #<Enumerator::Generator:{}>:each>", addr_str(r))));
    }
    let mut out = format!("#<Enumerator: {}:{}", inspect_str(th, r)?, sym_str(m));
    if !args.is_empty() {
        let parts: R<Vec<String>> = args.iter().map(|x| inspect_str(th, *x)).collect();
        out.push_str(&format!("({})", parts?.join(", ")));
    }
    out.push('>');
    Ok(str_from(out))
}
fn generator_class() -> Value {
    const_get_own(vm().c.enumerator, intern("Generator")).unwrap()
}
fn yielder_class() -> Value {
    const_get_own(vm().c.enumerator, intern("Yielder")).unwrap()
}
fn e_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(inline_new(c, Kind::Enumerator, Enum::new(Value::NIL, Value::NIL, &[], Value::NIL)))
}
fn e_initialize(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    crate::util::frozen_check(th, s)?;
    if a.len() > 1 {
        return Err(raise_argc(th, a.len(), 0, 1));
    }
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    let Some(e) = typed::<Enum>(s) else { return Err(th.type_error("wrong argument type (expected enumerator)")) };
    let g = new_object(generator_class());
    ivar_set_raw(g, intern("proc"), b);
    e.recv = g;
    e.meth = sym::EACH;
    e.size = arg(a, 0);
    wb(s, g);
    wb(s, e.size);
    Ok(s)
}
fn list_initialize(th: &mut Thread, s: Value, a: &[Value], src_class: &str) -> R {
    crate::util::frozen_check(th, s)?;
    let (a, _kw) = kwargs(th, a);
    let Some(e) = typed::<Enum>(s) else { return Err(th.type_error("wrong argument type (expected enumerator)")) };
    let src = new_object(hidden_class(src_class));
    ivar_set_raw(src, intern("enums"), ary_new(a));
    e.recv = src;
    e.meth = sym::EACH;
    wb(s, src);
    Ok(s)
}
fn uninit(th: &mut Thread, s: Value) -> R<()> {
    if let Some(l) = typed::<Lazy>(s) {
        return if l.src.is_nil() { Err(th.arg_error("uninitialized enumerator")) } else { Ok(()) };
    }
    if typed::<Enum>(s).is_none_or(|e| e.meth.is_nil()) {
        return Err(th.arg_error("uninitialized enumerator"));
    }
    Ok(())
}
fn e_s_new(th: &mut Thread, _c: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("no block given"));
    }
    let g = new_object(generator_class());
    ivar_set_raw(g, intern("proc"), b);
    make_enum(th, g, sym::EACH, vec![], arg(a, 0))
}
fn gen_each(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let p = ivar_get(s, intern("proc"));
    let y = new_object(yielder_class());
    ivar_set_raw(y, intern("blk"), b);
    let mut args = vec![y];
    args.extend_from_slice(a);
    call_proc(th, p, &args, Value::NIL)
}
fn y_yield(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let b = ivar_get(s, intern("blk"));
    if b.is_nil() {
        return Ok(Value::NIL);
    }
    yield_(th, b, a)
}
fn y_push(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    y_yield(th, s, a, b)?;
    Ok(s)
}


// ---- Enumerator.produce / Enumerator.product / chain ---------------------------------------
fn producer_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let p = ivar_get(s, intern("proc"));
    let has_init = ivar_get(s, intern("has_init")).truthy();
    let mut v = if has_init { ivar_get(s, intern("init")) } else { Value::NIL };
    if !has_init {
        match call_proc(th, p, &[Value::NIL], Value::NIL) {
            Ok(x) => v = x,
            Err(e) if is_a(th.pending(), vm().c.stop_iteration) => {
                let _ = e;
                th.clear_pending();
                return Ok(Value::NIL);
            }
            Err(e) => return Err(e),
        }
    }
    loop {
        yield1(th, b, v)?;
        match call_proc(th, p, &[v], Value::NIL) {
            Ok(x) => v = x,
            Err(e) => {
                if is_a(th.pending(), vm().c.stop_iteration) {
                    th.clear_pending();
                    let _ = e;
                    return Ok(Value::NIL);
                }
                return Err(e);
            }
        }
    }
}
fn e_s_produce(th: &mut Thread, _c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let a = &a[..];
    let mut size = float_new(f64::INFINITY);
    if let Some(h) = kw {
        let ks = call_str(th, h, "keys", &[])?;
        let mut bad = Vec::new();
        for k in ary_ref(ks).clone() {
            if k == intern("size") {
                size = hash_get(th, h, k)?.unwrap_or(Value::NIL);
            } else {
                bad.push(inspect_str(th, k)?);
            }
        }
        if !bad.is_empty() {
            return Err(th.arg_error(format!("unknown keyword{}: {}", if bad.len() > 1 { "s" } else { "" }, bad.join(", "))));
        }
    }
    if b.is_nil() {
        return Err(th.arg_error("no block given"));
    }
    check_args(th, a, 0, 1)?;
    let pc = const_get_own(vm().c.enumerator, intern("Producer")).unwrap();
    let g = new_object(pc);
    ivar_set_raw(g, intern("proc"), b);
    ivar_set_raw(g, intern("has_init"), bool_v(!a.is_empty()));
    ivar_set_raw(g, intern("init"), arg(a, 0));
    make_enum(th, g, sym::EACH, vec![], size)
}
fn product_rec(th: &mut Thread, lists: &[Value], i: usize, cur: Value, b: Value) -> R<()> {
    if i == lists.len() {
        let tuple = ary_new(ary_ref(cur).clone());
        yield1(th, b, tuple)?;
        return Ok(());
    }
    let src = lists[i];
    // enum_product: every source is walked with #each_entry
    with_block(th, &mut |th, xs| {
        let v = pack_args(xs);
        ary_push(cur, v);
        let r = product_rec(th, lists, i + 1, cur, b);
        ary(cur).pop();
        r.map(|_| Value::NIL)
    }, |th, p| call_blk(th, src, intern("each_entry"), &[], p))
    .map(|_| ())
}
fn product_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each", &[]);
    let enums = ivar_get(s, intern("enums"));
    let lists = ary_ref(enums).clone();
    let cur = ary_new(vec![]);
    product_rec(th, &lists, 0, cur, b)?;
    Ok(s)
}
fn e_s_product(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let _ = c;
    if let Some(h) = kw {
        if hash_len(h) > 0 {
            let ks = call_str(th, h, "keys", &[])?;
            let mut names = Vec::new();
            for k in ary_ref(ks).clone() {
                names.push(inspect_str(th, k)?);
            }
            return Err(th.arg_error(format!("unknown keywords: {}", names.join(", "))));
        }
    }
    let src = new_object(hidden_class("ProductSource"));
    ivar_set_raw(src, intern("enums"), ary_new(a.clone()));
    if b.truthy() {
        product_each(th, src, &[], b)?;
        return Ok(Value::NIL);
    }
    let pc = const_get_own(vm().c.enumerator, intern("Product")).unwrap();
    Ok(inline_new(pc, Kind::Enumerator, Enum::new(src, sym::EACH, &[], Value::NIL)))
}
fn product_size(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let enums = ivar_get(src_of(s), intern("enums"));
    if !is_array(enums) {
        return Err(th.arg_error("uninitialized enumerator"));
    }
    // enum_product_total_size: Integer sizes multiply, Infinity stays, anything else
    // (nil, NaN, other objects) gives nil; a zero size wins
    let mut acc = Value::fixnum(1);
    let mut inf = false;
    for e in ary_ref(enums).clone() {
        let n = call_opt(th, e, sym::SIZE, &[])?.unwrap_or(Value::NIL);
        if n == Value::fixnum(0) {
            return Ok(n);
        }
        if is_float(n) && float_val(n) == f64::INFINITY {
            inf = true;
            continue;
        }
        if !is_integer(n) {
            return Ok(Value::NIL);
        }
        acc = call_str(th, acc, "*", &[n])?;
    }
    Ok(if inf { float_new(f64::INFINITY) } else { acc })
}
fn chain_each(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each", a);
    let enums = ivar_get(s, intern("enums"));
    for (i, e) in ary_ref(enums).clone().into_iter().enumerate() {
        // enum_chain: `pos` = last enum whose #each was started (for #rewind)
        ivar_set_raw(s, intern("pos"), Value::fixnum(i as i64 + 1));
        call_blk(th, e, sym::EACH, a, b)?;
    }
    Ok(s)
}
/// Enumerator::Chain#rewind: rewind the started enums in reverse order.
fn chain_rewind(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    e_rewind_ext(s);
    let src = src_of(s);
    let enums = ivar_get(src, intern("enums"));
    let pos = ivar_get(src, intern("pos"));
    if !is_array(enums) || !pos.is_fixnum() {
        return Ok(s);
    }
    let list = ary_ref(enums).to_vec();
    let mut n = (pos.as_fixnum() as usize).min(list.len());
    while n > 0 {
        n -= 1;
        ivar_set_raw(src, intern("pos"), Value::fixnum(n as i64));
        let e = list[n];
        if respond_to(e, intern("rewind"), true) {
            call_str(th, e, "rewind", &[])?;
        }
    }
    Ok(s)
}
pub fn make_chain(_th: &mut Thread, list: Vec<Value>) -> R {
    let src = new_object(hidden_class("ChainSource"));
    ivar_set_raw(src, intern("enums"), ary_new(list));
    let cc = const_get_own(vm().c.enumerator, intern("Chain")).unwrap();
    Ok(inline_new(cc, Kind::Enumerator, Enum::new(src, sym::EACH, &[], Value::NIL)))
}
fn chain_size(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let enums = ivar_get(src_of(s), intern("enums"));
    if !is_array(enums) {
        return Err(th.arg_error("uninitialized enumerator"));
    }
    let mut acc = Value::fixnum(0);
    for e in ary_ref(enums).clone() {
        let n = call_opt(th, e, sym::SIZE, &[])?.unwrap_or(Value::NIL);
        if n.is_nil() {
            return Ok(Value::NIL);
        }
        // enum_chain_total_size: Infinity (or any non-Integer) ends the sum
        if !is_integer(n) {
            return Ok(if is_float(n) && float_val(n).is_infinite() { n } else { Value::NIL });
        }
        acc = call_str(th, acc, "+", &[n])?;
    }
    Ok(acc)
}
fn hidden_class(n: &str) -> Value {
    const_get_own(vm().c.enumerator, intern(n)).unwrap()
}
fn src_of(s: Value) -> Value {
    match typed::<Enum>(s) {
        Some(e) => e.recv,
        None => s,
    }
}
fn list_inspect(th: &mut Thread, s: Value, name: &str) -> R {
    let enums = ivar_get(src_of(s), intern("enums"));
    if !is_array(enums) {
        return Ok(str_from(format!("#<Enumerator::{}: uninitialized>", name)));
    }
    // compat12: the receiver's class path (a subclass shows its own name)
    let c = obj_class(s);
    let cn = if c == hidden_class(name) { format!("Enumerator::{}", name) } else { inspect_str(th, c)? };
    let body = crate::array::exec_recursive(s, Value::NIL, 6, None, || inspect_str(th, enums).map(Some))?;
    Ok(str_from(format!("#<{}: {}>", cn, body.as_deref().unwrap_or("..."))))
}

// ---- Lazy ----------------------------------------------------------------------------------
pub fn make_lazy(_th: &mut Thread, src: Value) -> R {
    let c = const_get_own(vm().c.enumerator, intern("Lazy")).unwrap();
    Ok(typed_new(c, Kind::Enumerator, Box::new(Lazy { src, ops: vec![] })))
}
/// Enumerator::Lazy.new(obj, size = nil) { |yielder, *values| ... }
fn lazy_initialize(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    crate::util::frozen_check(th, s)?; // rb_check_frozen (FrozenError on a frozen instance)
    if a.is_empty() || a.len() > 2 {
        return Err(raise_argc(th, a.len(), 1, 2));
    }
    if b.is_nil() {
        return Err(th.arg_error("tried to call lazy new without a block"));
    }
    let src = new_object(hidden_class("LazySource"));
    ivar_set_raw(src, intern("obj"), a[0]);
    ivar_set_raw(src, intern("blk"), b);
    ivar_set_raw(src, intern("size"), arg(a, 1));
    let Some(l) = typed::<Lazy>(s) else { return Err(th.type_error("wrong argument type (expected lazy enumerator)")) };
    l.src = src;
    l.ops.clear();
    wb(s, src);
    Ok(s)
}
fn lazy_src_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let obj = ivar_get(s, intern("obj"));
    let ub = ivar_get(s, intern("blk"));
    let y = new_object(yielder_class());
    ivar_set_raw(y, intern("blk"), b);
    let pair = ary_new(vec![ub, y]);
    let nb = native_proc(
        |th, p, a, _| {
            let pr = rproc(p).extra;
            let (ub, y) = (ary_ref(pr)[0], ary_ref(pr)[1]);
            let mut args = vec![y];
            args.extend_from_slice(a);
            call_proc(th, ub, &args, Value::NIL)
        },
        pair,
        -1,
        false,
    );
    call_blk(th, obj, sym::EACH, &[], nb)
}
fn lz(v: Value) -> &'static mut Lazy {
    typed::<Lazy>(v).expect("lazy")
}
fn lazy_need(th: &mut Thread, b: Value, name: &str) -> R<()> {
    if b.is_nil() {
        return Err(th.arg_error(format!("tried to call lazy {} without a block", name)));
    }
    Ok(())
}
fn lazy_add(th: &mut Thread, s: Value, op: u8, x: Value) -> R {
    let l = lz(s);
    let n = make_lazy(th, l.src)?;
    lz(n).ops = l.ops.clone();
    lz(n).ops.push((op, x));
    Ok(n)
}
/// Runs the pipeline, calling `sink` for each surviving value (return false to stop).
fn lazy_run(th: &mut Thread, s: Value, sink: &mut dyn FnMut(&mut Thread, Value) -> R<bool>) -> R<()> {
    lazy_run_args(th, s, &[], sink)
}
/// compat11: map/take_while/drop_while/filter_map see every value of a multi-value yield (CRuby LAZY_MEMO_PACKED)
/// until a stage replaces the value.
fn lz_yield(th: &mut Thread, b: Value, v: Value, multi: &Option<Vec<Value>>) -> R {
    match multi {
        Some(m) => yield_(th, b, m),
        None => yield1(th, b, v),
    }
}
/// `eargs` are passed to the source's each (Lazy#force(*args)).
fn lazy_run_args(th: &mut Thread, s: Value, eargs: &[Value], sink: &mut dyn FnMut(&mut Thread, Value) -> R<bool>) -> R<()> {
    let l = lz(s);
    let (src, ops) = (l.src, l.ops.clone());
    let mut counters: Vec<i64> = vec![0; ops.len()];
    let mut dropping: Vec<bool> = vec![true; ops.len()];
    // per-run state: seen-hash for uniq (9); zip sources (11) as Arrays or Ranges
    let state = ary_new(vec![]);
    for (op, _) in ops.iter() {
        ary_push(state, if *op == 9 { hash_new() } else { Value::NIL });
    }
    iterate(th, src, sym::EACH, eargs, &mut |th, args| {
        let mut v = pack_args(args);
        let mut multi: Option<Vec<Value>> = if args.len() > 1 { Some(args.to_vec()) } else { None };
        for (i, (op, x)) in ops.iter().enumerate() {
            match op {
                0 => {
                    v = lz_yield(th, *x, v, &multi)?;
                    multi = None;
                }
                1 => {
                    if !yield1(th, *x, v)?.truthy() {
                        return Ok(Value::NIL);
                    }
                }
                2 => {
                    if yield1(th, *x, v)?.truthy() {
                        return Ok(Value::NIL);
                    }
                }
                3 => {
                    if !lz_yield(th, *x, v, &multi)?.truthy() {
                        return Err(iter_break(th, Value::NIL));
                    }
                }
                4 => {
                    if dropping[i] && lz_yield(th, *x, v, &multi)?.truthy() {
                        return Ok(Value::NIL);
                    }
                    dropping[i] = false;
                }
                5 => {
                    if counters[i] >= x.as_fixnum() {
                        return Err(iter_break(th, Value::NIL));
                    }
                    counters[i] += 1;
                }
                6 => {
                    let r = lz_yield(th, *x, v, &multi)?;
                    multi = None;
                    if !r.truthy() {
                        return Ok(Value::NIL);
                    }
                    v = r;
                }
                7 => {
                    if counters[i] < x.as_fixnum() {
                        counters[i] += 1;
                        return Ok(Value::NIL);
                    }
                }
                8 => {
                    // x = [block, offset]; with a block the element passes through
                    // unchanged (lazy_with_index_proc)
                    let (blk, off) = if is_array(*x) { (ary_ref(*x)[0], ary_ref(*x)[1]) } else { (*x, Value::fixnum(0)) };
                    let idx = int_binop(th, IntOp::Add, off, fix(counters[i]))?;
                    counters[i] += 1;
                    if blk.is_nil() {
                        multi = None;
                        v = ary_new(vec![v, idx]);
                    } else {
                        yield_(th, blk, &[v, idx])?;
                    }
                }
                9 => {
                    let k = if x.is_nil() { v } else { yield1(th, *x, v)? };
                    let seen = ary_ref(state)[i];
                    if hash_get(th, seen, k)?.is_some() {
                        return Ok(Value::NIL);
                    }
                    hash_set(th, seen, k, Value::TRUE)?;
                }
                10 => {
                    if v.is_nil() {
                        return Ok(Value::NIL);
                    }
                }
                11 => {
                    let row = ary_new(vec![v]);
                    for &src in ary_ref(*x).clone().iter() {
                        let k = counters[i];
                        let item = if is_array(src) {
                            ary_ref(src).get(k as usize).copied().unwrap_or(Value::NIL)
                        } else if is_range(src) && is_integer(rrange(src).beg) {
                            let r = rrange(src);
                            let val = int_binop(th, IntOp::Add, r.beg, fix(k))?;
                            if !r.end.is_nil() && (call_str(th, val, if r.excl { ">=" } else { ">" }, &[r.end])?).truthy() { Value::NIL } else { val }
                        } else {
                            let arr = crate::enumerable::to_vec(th, src)?;
                            arr.get(k as usize).copied().unwrap_or(Value::NIL)
                        };
                        ary_push(row, item);
                    }
                    counters[i] += 1;
                    multi = None;
                    v = row;
                }
                12 | 13 => {
                    let (pat, blk) = (ary_ref(*x)[0], ary_ref(*x)[1]);
                    let m = call(th, pat, intern("==="), &[v])?.truthy();
                    if m != (*op == 12) {
                        return Ok(Value::NIL);
                    }
                    if !blk.is_nil() {
                        v = yield1(th, blk, v)?;
                        multi = None;
                    }
                }
                _ => {}
            }
        }
        if !sink(th, v)? {
            return Err(iter_break(th, Value::NIL));
        }
        // a take(n) that just reached n stops before pulling another element
        for (i, (op, x)) in ops.iter().enumerate() {
            if *op == 5 && counters[i] >= x.as_fixnum() {
                return Err(iter_break(th, Value::NIL));
            }
        }
        Ok(Value::NIL)
    })?;
    Ok(())
}
fn lazy_wrap(th: &mut Thread, e: Value) -> R {
    if typed::<Lazy>(e).is_some() {
        return Ok(e);
    }
    make_lazy(th, e)
}
fn to_sym_arg(th: &mut Thread, v: Value) -> R<Value> {
    if is_symbol(v) {
        return Ok(v);
    }
    if is_string(v) {
        return Ok(intern(&str_lossy(v)));
    }
    let i = inspect_str(th, v)?;
    Err(th.type_error(format!("{} is not a symbol nor a string", i)))
}
fn lazy_to_a(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    if lz(s).ops.iter().any(|(o, x)| *o == 5 && x.as_fixnum() == 0) {
        return Ok(out);
    }
    lazy_run_args(th, s, a, &mut |_, v| {
        ary_push(out, v);
        Ok(true)
    })?;
    Ok(out)
}
fn lazy_first(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = if a.is_empty() { None } else { Some(expect_int(th, a[0])?) };
    let out = ary_new(vec![]);
    if n == Some(0) {
        return Ok(out);
    }
    lazy_run(th, s, &mut |_, v| {
        ary_push(out, v);
        Ok(n.is_some_and(|n| (ary(out).len() as i64) < n))
    })?;
    Ok(match n {
        None => ary(out).first().copied().unwrap_or(Value::NIL),
        Some(_) => out,
    })
}
fn lazy_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    // compat11: no stages: the source's yields reach the block unpacked (multi-value yields)
    if lz(s).ops.is_empty() && !lz(s).src.is_nil() && !b.is_nil() {
        let src = lz(s).src;
        return call_blk(th, src, sym::EACH, _a, b);
    }
    lazy_run(th, s, &mut |th, v| {
        yield1(th, b, v)?;
        Ok(true)
    })?;
    Ok(s)
}

// ---- streaming slice_before/slice_after/chunk_while/slice_when/chunk ----------------------
/// kind: 0 slice_before, 1 slice_after, 2 chunk_while, 3 slice_when, 4 chunk.
/// Returns an Enumerator whose `each` streams over `src` (works on infinite sources).
pub fn make_slicer(th: &mut Thread, src: Value, kind: i64, pat: Value, blk: Value) -> R {
    let o = new_object(hidden_class("SlicerSource"));
    ivar_set_raw(o, intern("src"), src);
    ivar_set_raw(o, intern("kind"), fix(kind));
    ivar_set_raw(o, intern("pat"), if pat.is_undef() { Value::NIL } else { ary_new(vec![pat]) });
    ivar_set_raw(o, intern("blk"), blk);
    make_enum(th, o, sym::EACH, vec![], Value::NIL)
}
fn fresh_cur(st: Value) -> Value {
    let cur = ary_ref(st)[0];
    if !cur.is_nil() {
        return cur;
    }
    let c = ary_new(vec![]);
    ary_set(st, 0, c);
    c
}
fn st_set(st: Value, i: usize, v: Value) {
    ary_set(st, i, v);
}
fn slicer_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return make_enum(th, s, sym::EACH, vec![], Value::NIL);
    }
    let src = ivar_get(s, intern("src"));
    let kind = ivar_get(s, intern("kind")).as_fixnum();
    let pat = ivar_get(s, intern("pat"));
    let blk = ivar_get(s, intern("blk"));
    // state lives in a Ruby array so the GC sees it: [current slice or nil, last element / chunk key]
    let st = ary_new(vec![Value::NIL, Value::UNDEF]);
    let alone = intern("_alone");
    let sep = intern("_separator");
    crate::enumerable::each_val(th, src, &mut |th, x| {
        match kind {
            0 | 1 => {
                let hit = if pat.is_nil() { yield1(th, blk, x)?.truthy() } else { call(th, ary_ref(pat)[0], intern("==="), &[x])?.truthy() };
                let cur = ary_ref(st)[0];
                if kind == 0 && hit && !cur.is_nil() {
                    st_set(st, 0, Value::NIL);
                    yield1(th, b, cur)?;
                }
                let cur = fresh_cur(st);
                ary_push(cur, x);
                if kind == 1 && hit {
                    st_set(st, 0, Value::NIL);
                    yield1(th, b, cur)?;
                }
            }
            2 | 3 => {
                let last = ary_ref(st)[1];
                if !last.is_undef() {
                    let r = yield_(th, blk, &[last, x])?.truthy();
                    if r == (kind == 3) {
                        let cur = ary_ref(st)[0];
                        st_set(st, 0, Value::NIL);
                        yield1(th, b, cur)?;
                    }
                }
                st_set(st, 1, x);
                let cur = fresh_cur(st);
                ary_push(cur, x);
            }
            _ => {
                let k = yield1(th, blk, x)?;
                let flush = |th: &mut Thread| -> R<()> {
                    let cur = ary_ref(st)[0];
                    if !cur.is_nil() {
                        st_set(st, 0, Value::NIL);
                        let pair = ary_new(vec![ary_ref(st)[1], cur]);
                        yield1(th, b, pair)?;
                    }
                    Ok(())
                };
                if k.is_nil() || k == sep {
                    flush(th)?;
                    st_set(st, 1, Value::UNDEF);
                    return Ok(());
                }
                if k == alone {
                    flush(th)?;
                    st_set(st, 1, Value::UNDEF);
                    let pair = ary_new(vec![k, ary_new(vec![x])]);
                    yield1(th, b, pair)?;
                    return Ok(());
                }
                if is_symbol(k) && sym_str(k).starts_with('_') {
                    return Err(th.runtime_error("symbols beginning with an underscore are reserved"));
                }
                let ck = ary_ref(st)[1];
                if !ck.is_undef() && !ary_ref(st)[0].is_nil() && !call(th, k, intern("=="), &[ck])?.truthy() {
                    flush(th)?;
                }
                st_set(st, 1, k);
                let cur = fresh_cur(st);
                ary_push(cur, x);
            }
        }
        Ok(())
    })?;
    let cur = ary_ref(st)[0];
    if !cur.is_nil() {
        if kind == 4 {
            let pair = ary_new(vec![ary_ref(st)[1], cur]);
            yield1(th, b, pair)?;
        } else {
            yield1(th, b, cur)?;
        }
    }
    Ok(Value::NIL)
}
/// Source of Lazy#flat_map: yields each element of the block's Array (or to_ary / lazy) result.
fn lazy_flat_src_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let src = ivar_get(s, intern("src"));
    let blk = ivar_get(s, intern("blk"));
    iterate(th, src, sym::EACH, &[], &mut |th, args| {
        let r = yield_(th, blk, args)?;
        if is_array(r) {
            for e in ary_ref(r).clone() {
                yield1(th, b, e)?;
            }
        } else if respond_to(r, intern("force"), false) && respond_to(r, sym::EACH, false) {
            crate::enumerable::each_val(th, r, &mut |th, e| {
                yield1(th, b, e)?;
                Ok(())
            })?;
        } else if respond_to(r, intern("to_ary"), true) {
            let x = call(th, r, intern("to_ary"), &[])?;
            if is_array(x) {
                for e in ary_ref(x).clone() {
                    yield1(th, b, e)?;
                }
            } else {
                yield1(th, b, r)?;
            }
        } else {
            yield1(th, b, r)?;
        }
        Ok(Value::NIL)
    })?;
    Ok(Value::NIL)
}

// ---- ArithmeticSequence ---------------------------------------------------------------------
pub fn arith_seq(beg: Value, end: Value, step: Value, excl: bool, from_range: bool) -> Value {
    let c = const_get_own(vm().c.enumerator, intern("ArithmeticSequence")).unwrap();
    inline_new(c, Kind::Enumerator, ArithSeq { beg, end, step, excl, from_range, pct: false, nostep: false })
}
pub fn arith_seq_pct(beg: Value, end: Value, step: Value, excl: bool) -> Value {
    let v = arith_seq(beg, end, step, excl, true);
    aseq(v).pct = true;
    v
}
/// compat11: mark a sequence as built without an explicit step.
pub fn arith_seq_nostep(v: Value) -> Value {
    aseq(v).nostep = true;
    v
}
fn aseq(v: Value) -> &'static mut ArithSeq {
    typed::<ArithSeq>(v).expect("arith seq")
}
/// Number of elements without iterating (CRuby arith_seq_size / ruby_float_step_size).
fn as_size(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let q = aseq(s);
    let (beg, end, step, excl) = (q.beg, q.end, q.step, q.excl);
    if is_float(beg) || is_float(end) || is_float(step) {
        let (b, st) = (expect_f64(th, beg)?, expect_f64(th, step)?);
        let e = if end.is_nil() { if st < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY } } else { expect_f64(th, end)? };
        // CRuby arith_seq_size: ruby_float_step_size
        let n = crate::numeric::float_step_size(b, e, st, excl);
        if n.is_infinite() {
            return Ok(float_new(n));
        }
        if n < 4.6e18 {
            return Ok(Value::fixnum(n as i64));
        }
        return call(th, float_new(n), intern("to_i"), &[]);
    }
    if end.is_nil() {
        return Ok(float_new(f64::INFINITY));
    }
    if num_to_f64(step) == Some(0.0) {
        return Ok(float_new(f64::INFINITY));
    }
    let zero = Value::fixnum(0);
    let pos = call(th, step, sym::GT, &[zero])?.truthy();
    let diff = call(th, end, sym::MINUS, &[beg])?;
    if (pos && call(th, diff, sym::LT, &[zero])?.truthy()) || (!pos && call(th, diff, sym::GT, &[zero])?.truthy()) {
        return Ok(zero);
    }
    let n = call_str(th, diff, "div", &[step])?;
    let exact = call_str(th, diff, "%", &[step])?;
    let n = if excl && num_to_f64(exact) == Some(0.0) { n } else { call(th, n, sym::PLUS, &[Value::fixnum(1)])? };
    Ok(n)
}
fn as_each(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let q = aseq(s);
    let (beg, end, step, excl) = (q.beg, q.end, q.step, q.excl);
    if is_float(beg) || is_float(end) || is_float(step) {
        let (x, st) = (expect_f64(th, beg)?, expect_f64(th, step)?);
        let e = if end.is_nil() { if st < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY } } else { expect_f64(th, end)? };
        crate::numeric::float_step(th, x, e, st, excl, b)?;
        return Ok(s);
    }
    if !(beg.is_fixnum() && step.is_fixnum() && (end.is_nil() || end.is_fixnum())) {
        let zero = Value::fixnum(0);
        let neg = call(th, step, sym::LT, &[zero])?.truthy();
        let mut i = beg;
        loop {
            if !end.is_nil() {
                let past = call(th, i, if neg { sym::LT } else { sym::GT }, &[end])?.truthy();
                if past || excl && call(th, i, intern("=="), &[end])?.truthy() {
                    break;
                }
            }
            yield1(th, b, i)?;
            i = call(th, i, sym::PLUS, &[step])?;
        }
        return Ok(s);
    }
    let (mut i, st) = (expect_int(th, beg)?, expect_int(th, step)?);
    let e = if end.is_nil() { None } else { Some(expect_int(th, end)?) };
    loop {
        if let Some(e) = e {
            if st > 0 && (i > e || excl && i == e) || st < 0 && (i < e || excl && i == e) {
                break;
            }
        }
        yield1(th, b, fix(i))?;
        i += st;
    }
    Ok(s)
}
fn as_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let q = aseq(s);
    let (b, e, st, ex, fr) = (q.beg, q.end, q.step, q.excl, q.from_range);
    let bs = inspect_str(th, b)?;
    let es = if e.is_nil() { String::new() } else { inspect_str(th, e)? };
    let ss = inspect_str(th, st)?;
    let ns = q.nostep;
    Ok(str_from(if fr {
        let r = format!("({}{}{})", bs, if ex { "..." } else { ".." }, es);
        if ns { format!("({}.step)", r) } else { format!("({}.{}({}))", r, if q.pct { "%" } else { "step" }, ss) }
    } else if ns {
        format!("({}.step({}))", bs, if e.is_nil() { "nil".to_string() } else { es })
    } else {
        format!("({}.step({}, {}))", bs, if e.is_nil() { "nil".to_string() } else { es }, ss)
    }))
}

pub fn init() {
    let c = &vm().c;
    let e = c.enumerator;
    include_module(main_thread(), e, c.enumerable).ok();
    cdata(e).alloc = Some(e_alloc);
    def_private(e, "initialize", -1, e_initialize);
    def_s(e, "produce", -1, e_s_produce);
    def_s(e, "product", -1, e_s_product);
    let pc = define_class_under(e, "Producer", c.object);
    def(pc, "each", 0, producer_each);
    let prs = define_class_under(e, "ProductSource", c.object);
    def(prs, "each", 0, product_each);
    let chs = define_class_under(e, "ChainSource", c.object);
    def(chs, "each", -1, chain_each);
    let prc = define_class_under(e, "Product", e);
    def_private(prc, "initialize", -1, |th, s, a, _| list_initialize(th, s, a, "ProductSource"));
    def(prc, "size", 0, product_size);
    // compat12: enum_product_rewind calls #rewind on each enumerable, in order
    def(prc, "rewind", 0, |th, s, _, _| {
        e_rewind_ext(s);
        let enums = ivar_get(src_of(s), intern("enums"));
        if is_array(enums) {
            for e in ary_ref(enums).to_vec() {
                if respond_to(e, intern("rewind"), true) {
                    call_str(th, e, "rewind", &[])?;
                }
            }
        }
        Ok(s)
    });
    def_private(prc, "initialize_copy", 1, |th, s, a, _| {
        let o = a[0];
        if s == o {
            return Ok(s);
        }
        if is_frozen(s) {
            return Err(raise_frozen(th, s));
        }
        if obj_class(o) != obj_class(s) {
            return Err(th.type_error("initialize_copy should take same class object"));
        }
        let enums = typed::<Enum>(o).map(|e| e.recv).filter(|r| r.is_heap()).map(|r| ivar_get(r, intern("enums")));
        let Some(enums) = enums.filter(|v| is_array(*v)) else { return Err(th.arg_error("uninitialized product")) };
        let list = ary_ref(enums).to_vec();
        list_initialize(th, s, &list, "ProductSource")
    });
    def(prc, "each", 0, |th, s, a, b| {
        need_block!(th, b, s, "each", a);
        e_each(th, s, a, b)?;
        Ok(s)
    });
    def(prc, "inspect", 0, |th, s, _, _| list_inspect(th, s, "Product"));
    def(prc, "to_s", 0, |th, s, _, _| list_inspect(th, s, "Product"));
    let chc = define_class_under(e, "Chain", e);
    def_private(chc, "initialize", -1, |th, s, a, _| list_initialize(th, s, a, "ChainSource"));
    def(chc, "size", 0, chain_size);
    def(chc, "rewind", 0, chain_rewind);
    def(chc, "inspect", 0, |th, s, _, _| list_inspect(th, s, "Chain"));
    def(chc, "to_s", 0, |th, s, _, _| list_inspect(th, s, "Chain"));
    def(e, "+", 1, |th, s, a, _| make_chain(th, vec![s, a[0]]));
    def(c.enumerable, "chain", -1, |th, s, a, _| { let mut v = vec![s]; v.extend_from_slice(a); make_chain(th, v) });
    def(e, "each", -1, e_each);
    def(e, "next", 0, e_next);
    def(e, "peek", 0, e_peek);
    def(e, "feed", 1, |th, s, a, _| {
        if ivar_get(s, intern("__feed")).truthy() {
            return Err(th.type_error("feed value already set".to_string()));
        }
        ivar_set_raw(s, intern("__feed"), ary_new(vec![a[0]]));
        Ok(Value::NIL)
    });
    def(e, "rewind", 0, |th, s, _, _| {
        en(s).pos = 0;
        e_rewind_ext(s);
        let r = en(s).recv;
        if respond_to(r, intern("rewind"), true) && !r.is_nil() {
            call_str(th, r, "rewind", &[])?;
        }
        Ok(s)
    });
    def(e, "next_values", 0, e_next_values);
    def(e, "peek_values", 0, e_peek_values);
    def(e, "size", 0, e_size);
    def(e, "with_index", -1, e_with_index);
    def(e, "each_with_index", 0, |th, s, _, b| e_with_index(th, s, &[], b));
    def(e, "with_object", 1, e_with_object);
    def_alias(e, "each_with_object", "with_object");
    def(e, "inspect", 0, e_inspect);
    def(e, "to_s", 0, e_inspect);
    let g = define_class_under(e, "Generator", c.object);
    include_module(main_thread(), g, c.enumerable).ok();
    def(g, "each", -1, gen_each);
    let y = define_class_under(e, "Yielder", c.object);
    def(y, "yield", -1, y_yield);
    def(y, "call", -1, y_yield);
    def(y, "<<", 1, y_push);
    def(y, "to_proc", 0, |_, s, _, _| Ok(native_proc(|th, p, a, _| { let y = rproc(p).extra; y_yield(th, y, a, Value::NIL) }, s, -1, true)));
    let lzc = define_class_under(e, "Lazy", e);
    cdata(lzc).alloc = Some(|_, c| Ok(typed_new(c, Kind::Enumerator, Box::new(Lazy { src: Value::NIL, ops: vec![] }))));
    def_private(lzc, "initialize", -1, lazy_initialize);
    let lsc = define_class_under(e, "LazySource", c.object);
    def(lsc, "each", -1, lazy_src_each);
    def(lzc, "map", 0, |th, s, _, b| { lazy_need(th, b, "map")?; lazy_add(th, s, 0, b) });
    def_alias(lzc, "collect", "map");
    def(lzc, "select", 0, |th, s, _, b| { lazy_need(th, b, "select")?; lazy_add(th, s, 1, b) });
    def_alias(lzc, "filter", "select");
    def_alias(lzc, "find_all", "select");
    def(lzc, "reject", 0, |th, s, _, b| { lazy_need(th, b, "reject")?; lazy_add(th, s, 2, b) });
    def(lzc, "take_while", 0, |th, s, _, b| { lazy_need(th, b, "take_while")?; lazy_add(th, s, 3, b) });
    def(lzc, "drop_while", 0, |th, s, _, b| { lazy_need(th, b, "drop_while")?; lazy_add(th, s, 4, b) });
    def(lzc, "take", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; lazy_add(th, s, 5, fix(n)) });
    def(lzc, "filter_map", 0, |th, s, _, b| { lazy_need(th, b, "filter_map")?; lazy_add(th, s, 6, b) });
    def(lzc, "drop", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; lazy_add(th, s, 7, fix(n)) });
    def(lzc, "with_index", -1, |th, s, a, b| {
        check_args(th, a, 0, 1)?;
        let off = match a.first() { None => Value::fixnum(0), Some(v) if v.is_nil() => Value::fixnum(0), Some(&v) => expect_integer(th, v)? };
        lazy_add(th, s, 8, ary_new(vec![b, off]))
    });
    def(lzc, "each_with_index", 0, |th, s, _, b| lazy_add(th, s, 8, b));
    def(lzc, "uniq", 0, |th, s, _, b| lazy_add(th, s, 9, b));
    def(lzc, "size", 0, |th, s, _, _| {
        let l = lz(s);
        if l.src.is_nil() || !l.ops.iter().all(|(o, _)| matches!(o, 0 | 5 | 7 | 8 | 11)) {
            return Ok(Value::NIL);
        }
        let ops = l.ops.clone();
        let mut sz = if is_kind(l.src, Kind::Object) && obj_class(l.src) == hidden_class("LazySource") {
            let sz = ivar_get(l.src, intern("size"));
            if is_proc(sz) { call_proc(th, sz, &[], Value::NIL)? } else { sz }
        } else {
            call_opt(th, l.src, sym::SIZE, &[])?.unwrap_or(Value::NIL)
        };
        // lazy_take_size: min(n, receiver size)
        for (o, x) in ops {
            if o == 5 && !sz.is_nil() && call(th, x, intern("<"), &[sz])?.truthy() {
                sz = x;
            }
            // compat11 lazy_drop_size: max(receiver size - n, 0)
            if o == 7 && !sz.is_nil() {
                let d = call(th, sz, sym::MINUS, &[x])?;
                sz = if call(th, d, sym::LT, &[Value::fixnum(0)])?.truthy() { Value::fixnum(0) } else { d };
            }
        }
        Ok(sz)
    });
    def(lzc, "grep", 1, |th, s, a, b| lazy_add(th, s, 12, ary_new(vec![a[0], b])));
    def(lzc, "grep_v", 1, |th, s, a, b| lazy_add(th, s, 13, ary_new(vec![a[0], b])));
    def(lzc, "compact", 0, |th, s, _, _| lazy_add(th, s, 10, Value::NIL));
    def(lzc, "zip", -1, |th, s, a, b| {
        // compat12 (lazy_zip): non-lists must respond to #each; a block makes it eager
        for &x in a {
            if !is_array(x) && !respond_to(x, sym::EACH, true) {
                return Err(th.type_error(format!("wrong argument type {} (must respond to :each)", class_name(obj_class(x)))));
            }
        }
        if b.truthy() {
            let e = make_enum(th, s, sym::EACH, vec![], Value::NIL)?;
            return call_blk(th, e, intern("zip"), a, b);
        }
        lazy_add(th, s, 11, ary_new(a.to_vec()))
    });
    def(lzc, "first", -1, lazy_first);
    let sls = define_class_under(e, "SlicerSource", c.object);
    def(sls, "each", 0, slicer_each);
    let lfs = define_class_under(e, "LazyFlatSource", c.object);
    def(lfs, "each", 0, lazy_flat_src_each);
    def(lzc, "flat_map", 0, |th, s, _, b| {
        if b.is_nil() {
            return Err(th.arg_error("tried to call lazy flat_map without a block"));
        }
        let o = new_object(hidden_class("LazyFlatSource"));
        ivar_set_raw(o, intern("src"), s);
        ivar_set_raw(o, intern("blk"), b);
        make_lazy(th, o)
    });
    def_alias(lzc, "collect_concat", "flat_map");
    def(lzc, "slice_before", -1, |th, s, a, b| { let e = crate::enumerable::slicer_for(th, s, a, b, 0)?; lazy_wrap(th, e) });
    def(lzc, "slice_after", -1, |th, s, a, b| { let e = crate::enumerable::slicer_for(th, s, a, b, 1)?; lazy_wrap(th, e) });
    def(lzc, "chunk_while", -1, |th, s, a, b| { let e = crate::enumerable::slicer_for(th, s, a, b, 2)?; lazy_wrap(th, e) });
    def(lzc, "slice_when", -1, |th, s, a, b| { let e = crate::enumerable::slicer_for(th, s, a, b, 3)?; lazy_wrap(th, e) });
    def(lzc, "chunk", -1, |th, s, a, b| { let e = crate::enumerable::slicer_for(th, s, a, b, 4)?; lazy_wrap(th, e) });
    let lte: fn(&mut Thread, Value, &[Value], Value) -> R = |th, s, a, b| {
        let (m, rest) = if a.is_empty() { (sym::EACH, a) } else { (to_sym_arg(th, a[0])?, &a[1..]) };
        // Lazy#with_index builds a stage even with a block. The enumerator
        // produced by to_enum must use Enumerator's yielding implementation.
        let src = if m == intern("with_index") || m == intern("each_with_index") {
            make_enum(th, s, sym::EACH, vec![], Value::NIL)?
        } else {
            s
        };
        let e = make_enum(th, src, m, rest.to_vec(), b)?;
        if b.is_nil() {
            // lazy_to_enum without a size block: #size is nil
            ivar_set_raw(e, intern("__size_nil"), Value::TRUE);
        }
        lazy_wrap(th, e)
    };
    def(lzc, "to_enum", -1, lte);
    def(lzc, "enum_for", -1, lte);
    def(lzc, "to_a", 0, lazy_to_a);
    def(lzc, "force", -1, lazy_to_a);
    def(lzc, "each", 0, lazy_each);
    def(lzc, "lazy", 0, |_, s, _, _| Ok(s));
    def(lzc, "eager", 0, |th, s, _, _| make_enum(th, s, sym::EACH, vec![], Value::NIL)); // compat11: no enumeration until used
    def(lzc, "inspect", 0, |th, s, _, _| { let src = lz(s).src; if src.is_nil() { return Ok(str_from("#<Enumerator::Lazy: uninitialized>")); } Ok(str_from(format!("#<Enumerator::Lazy: {}>", inspect_str(th, src)?))) });
    let asc = define_class_under(e, "ArithmeticSequence", e);
    undef_method(singleton_class_of(asc).unwrap(), sym::NEW);
    // compat11: CRuby rb_undef_alloc_func: allocate exists and raises TypeError
    def_s(asc, "allocate", 0, |th, s, _, _| Err(th.type_error(format!("allocator undefined for {}", class_name(s)))));
    def(asc, "each", 0, as_each);
    def(asc, "inspect", 0, as_inspect);
    def(asc, "to_s", 0, as_inspect);
    def(asc, "begin", 0, |_, s, _, _| Ok(aseq(s).beg));
    def(asc, "end", 0, |_, s, _, _| Ok(aseq(s).end));
    def(asc, "step", 0, |_, s, _, _| Ok(aseq(s).step));
    def(asc, "last", -1, |th, s, a, _| {
        let v = crate::enumerable::to_vec(th, s)?;
        match a.first() {
            None => Ok(v.last().copied().unwrap_or(Value::NIL)),
            Some(&n) => { let n = expect_int(th, n)?.max(0) as usize; Ok(ary_new(v[v.len().saturating_sub(n)..].to_vec())) }
        }
    });
    def(asc, "==", 1, |th, s, a, _| {
        let Some(o) = typed::<ArithSeq>(a[0]) else { return Ok(Value::FALSE) };
        let q = aseq(s);
        let (b1, e1, s1, x1) = (q.beg, q.end, q.step, q.excl);
        let (b2, e2, s2, x2) = (o.beg, o.end, o.step, o.excl);
        Ok(bool_v(x1 == x2 && rb_eq(th, b1, b2)? && rb_eq(th, e1, e2)? && rb_eq(th, s1, s2)?))
    });
    def(asc, "exclude_end?", 0, |_, s, _, _| Ok(bool_v(aseq(s).excl)));
    // compat11: hash from begin, end, step and exclude_end? (CRuby arith_seq_hash)
    def(asc, "hash", 0, |th, s, _, _| {
        let q = aseq(s);
        let (b, e, st, x) = (q.beg, q.end, q.step, q.excl);
        let a = ary_new(vec![bool_v(x), b, e, st]);
        call(th, a, intern("hash"), &[])
    });
    def(asc, "size", 0, as_size);
    def(asc, "next", 0, |th, s, _, _| { let _ = s; Err(th.raise(vm().c.not_implemented_error, "ArithmeticSequence#next is not supported yet")) });
}
