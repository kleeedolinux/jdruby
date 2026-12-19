//! Random: MT19937 with CRuby's seeding, float and limited-integer algorithms, so seeded
//! sequences (`Random.new(42).rand(100)`, `srand(1); rand`, `shuffle(random:)`) match CRuby.
use crate::util::*;
use jdruby_runtime::*;
use num_bigint::{BigInt, Sign};
use num_traits::{Signed, Zero};

const N: usize = 624;
const M: usize = 397;
#[derive(Clone)]
pub struct Mt {
    st: [u32; N],
    idx: usize,
    pub seed: BigInt,
}
impl Payload for Mt {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl Mt {
    fn init_genrand(s: u32) -> [u32; N] {
        let mut st = [0u32; N];
        st[0] = s;
        for i in 1..N {
            st[i] = 1812433253u32.wrapping_mul(st[i - 1] ^ (st[i - 1] >> 30)).wrapping_add(i as u32);
        }
        st
    }
    pub fn from_seed(seed: &BigInt) -> Mt {
        let (_, mut key) = seed.abs().to_u32_digits();
        if key.is_empty() {
            key.push(0);
        }
        let multi = key.len() > 1;
        if multi && *key.last().unwrap() == 1 {
            key.pop();
        }
        if !multi {
            return Mt { st: Mt::init_genrand(key[0]), idx: N, seed: seed.clone() };
        }
        let mut st = Mt::init_genrand(19650218);
        let (mut i, mut j) = (1usize, 0usize);
        let len = key.len();
        let mut k = N.max(len);
        while k > 0 {
            st[i] = (st[i] ^ (st[i - 1] ^ (st[i - 1] >> 30)).wrapping_mul(1664525)).wrapping_add(key[j]).wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                st[0] = st[N - 1];
                i = 1;
            }
            if j >= len {
                j = 0;
            }
            k -= 1;
        }
        k = N - 1;
        while k > 0 {
            st[i] = (st[i] ^ (st[i - 1] ^ (st[i - 1] >> 30)).wrapping_mul(1566083941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                st[0] = st[N - 1];
                i = 1;
            }
            k -= 1;
        }
        st[0] = 0x8000_0000;
        Mt { st, idx: N, seed: seed.clone() }
    }
    fn next_state(&mut self) {
        const UPPER: u32 = 0x8000_0000;
        const LOWER: u32 = 0x7fff_ffff;
        let mag = |y: u32| if y & 1 == 1 { 0x9908_b0df } else { 0 };
        for kk in 0..N {
            let y = (self.st[kk] & UPPER) | (self.st[(kk + 1) % N] & LOWER);
            self.st[kk] = self.st[(kk + M) % N] ^ (y >> 1) ^ mag(y);
        }
        self.idx = 0;
    }
    pub fn genrand_int32(&mut self) -> u32 {
        if self.idx >= N {
            self.next_state();
        }
        let mut y = self.st[self.idx];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }
    pub fn genrand_real_incl(&mut self) -> f64 {
        let a = self.genrand_int32() as u128;
        let b = self.genrand_int32() as u128;
        let x = (a << 32) | b;
        let m: u128 = (1u128 << 53) | 1;
        let r = ((x * m) >> 64) as u64 as f64;
        r / 9007199254740992.0
    }
    pub fn genrand_real(&mut self) -> f64 {
        let a = (self.genrand_int32() >> 5) as f64;
        let b = (self.genrand_int32() >> 6) as f64;
        (a * 67108864.0 + b) * (1.0 / 9007199254740992.0)
    }
    /// Uniform integer in 0..=limit (CRuby `limited_rand`).
    pub fn limited(&mut self, limit: u64) -> u64 {
        if limit == 0 {
            return 0;
        }
        let mask = {
            let mut m = limit;
            m |= m >> 1;
            m |= m >> 2;
            m |= m >> 4;
            m |= m >> 8;
            m |= m >> 16;
            m |= m >> 32;
            m
        };
        'retry: loop {
            let mut val: u64 = 0;
            for i in (0..2).rev() {
                if (mask >> (i * 32)) & 0xffff_ffff != 0 {
                    val |= (self.genrand_int32() as u64) << (i * 32);
                    val &= mask;
                    if limit < val {
                        continue 'retry;
                    }
                }
            }
            return val;
        }
    }
    /// Uniform BigInt in 0..=limit for big limits (CRuby `limited_big_rand`, simplified).
    fn limited_big(&mut self, limit: &BigInt) -> BigInt {
        let (_, words) = limit.to_u32_digits();
        loop {
            let mut out = vec![0u32; words.len()];
            let mut boundary = true;
            let mut over = false;
            for i in (0..words.len()).rev() {
                let lim = words[i];
                let mask = if boundary { let mut m = lim; m |= m >> 1; m |= m >> 2; m |= m >> 4; m |= m >> 8; m |= m >> 16; m } else { u32::MAX };
                let r = if mask != 0 { self.genrand_int32() & mask } else { 0 };
                if boundary {
                    if r > lim {
                        over = true;
                        break;
                    }
                    if r < lim {
                        boundary = false;
                    }
                }
                out[i] = r;
            }
            if !over {
                return BigInt::from_slice(Sign::Plus, &out);
            }
        }
    }
}
fn random_buffer(th: &mut Thread, n: i64) -> R<Vec<u8>> {
    let n = usize::try_from(n).map_err(|_| th.arg_error("negative string size (or size too big)"))?;
    let mut b = Vec::new();
    b.try_reserve_exact(n).map_err(|_| th.raise(vm().c.no_memory_error, "failed to allocate memory"))?;
    b.resize(n, 0);
    Ok(b)
}
/// Random.urandom uses only OS entropy. Interrupted reads are retried
/// and an unavailable entropy source becomes a Ruby exception.
fn os_random(th: &mut Thread, n: i64) -> R {
    let mut b = random_buffer(th, n)?;
    let mut off = 0;
    while off < b.len() {
        let r = unsafe { libc::getrandom(b[off..].as_mut_ptr() as *mut _, b.len() - off, 0) };
        if r < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if r <= 0 {
            return Err(th.runtime_error("failed to get urandom"));
        }
        off += r as usize;
    }
    Ok(str_from_vec(b, ENC_BINARY))
}
fn new_seed() -> BigInt {
    let mut b = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).is_ok();
    if !ok {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1);
        b = (t ^ (std::process::id() as u128) << 64).to_le_bytes();
    }
    BigInt::from_bytes_le(Sign::Plus, &b)
}
thread_local! {
    static DEFAULT: std::cell::RefCell<Option<Mt>> = const { std::cell::RefCell::new(None) };
}
fn with_default<T>(f: impl FnOnce(&mut Mt) -> T) -> T {
    DEFAULT.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_none() {
            *d = Some(Mt::from_seed(&new_seed()));
        }
        f(d.as_mut().unwrap())
    })
}
/// Generator of `random:` keyword / Random instance, or the default one.
pub fn with_gen<T>(gen: Value, f: impl FnOnce(&mut Mt) -> T) -> T {
    match typed::<Mt>(gen) {
        Some(m) => f(m),
        None => with_default(f),
    }
}
pub fn rand_u32() -> u32 {
    with_default(|m| m.genrand_int32())
}
pub fn rand_float() -> f64 {
    with_default(|m| m.genrand_real())
}
/// Uniform integer 0..=limit using generator `gen` (nil = default; other objects: call #rand).
pub fn ulong_limited(th: &mut Thread, gen: Value, limit: u64) -> R<u64> {
    if gen.is_nil() || typed::<Mt>(gen).is_some() {
        return Ok(with_gen(gen, |m| m.limited(limit)));
    }
    let v = call_str(th, gen, "rand", &[int_from_i64(limit as i64 + 1)])?;
    let n = expect_int(th, v)?;
    if n < 0 {
        return Err(th.range_error(format!("random number too small {}", n)));
    }
    if n as u64 > limit {
        return Err(th.range_error(format!("random number too big {}", n)));
    }
    Ok(n as u64)
}
fn float_value(th: &mut Thread, v: Value) -> R<f64> {
    let f = expect_f64(th, v)?;
    if !f.is_finite() {
        return Err(th.raise(vm().c.float_domain_error, float_to_s(f)));
    }
    Ok(f)
}
fn invalid_arg(th: &mut Thread, v: Value) -> R {
    let s = inspect_str(th, v)?;
    Err(th.arg_error(format!("invalid argument - {}", s)))
}
/// `rand(lim)` / `Random#rand(lim)`; `kernel` = Kernel#rand semantics (negatives abs, 0 => float).
pub fn rand_with(th: &mut Thread, gen: Value, lim: Option<Value>, kernel: bool) -> R {
    let lim = match lim {
        None => return Ok(float_new(with_gen(gen, |m| m.genrand_real()))),
        Some(v) if v.is_nil() && kernel => return Ok(float_new(with_gen(gen, |m| m.genrand_real()))),
        Some(v) => v,
    };
    if is_float(lim) {
        let f = float_value(th, lim)?;
        let f = if kernel { f.abs() } else { f };
        if kernel {
            // Kernel#rand(1.5) truncates to an Integer limit
            let n = f.trunc() as i64;
            if n == 0 {
                return Ok(float_new(with_gen(gen, |m| m.genrand_real())));
            }
            return Ok(int_from_i64(with_gen(gen, |m| m.limited(n as u64 - 1)) as i64));
        }
        if f <= 0.0 {
            return invalid_arg(th, lim);
        }
        return Ok(float_new(with_gen(gen, |m| m.genrand_real()) * f));
    }
    if is_range(lim) {
        let r = rrange(lim);
        let (b, e, excl) = (r.beg, r.end, r.excl);
        if b.is_nil() || e.is_nil() {
            return Err(th.raise(vm().c.range_error, "cannot get the last element of endless range"));
        }
        // For a user-defined range the difference determines the sampling
        // type. Add the offset back through Ruby so the result keeps its type.
        let numeric = |v| is_integer(v) || is_float(v);
        let width = if numeric(b) && numeric(e) { None } else { Some(call(th, e, intern("-"), &[b])?) };
        if width.map_or(is_float(b) || is_float(e), is_float) {
            let (lo, hi) = match width {
                Some(w) => (0.0, float_val(w)),
                None => (float_value(th, b)?, float_value(th, e)?),
            };
            if hi < lo || excl && hi == lo {
                return if kernel { Ok(Value::NIL) } else { invalid_arg(th, lim) };
            }
            let x = with_gen(gen, |m| if excl { m.genrand_real() } else { m.genrand_real_incl() });
            let span = hi - lo;
            let v = lo + x * span;
            let result = float_new(v);
            return if width.is_some() { call(th, b, intern("+"), &[result]) } else { Ok(result) };
        }
        let lo = if width.is_some() { BigInt::zero() } else { big_of(b) };
        let hi = big_of(expect_integer(th, width.unwrap_or(e))?) - if excl { 1 } else { 0 };
        if hi < lo {
            return if kernel { Ok(Value::NIL) } else { invalid_arg(th, lim) };
        }
        let span = &hi - &lo;
        let off = match num_traits::ToPrimitive::to_u64(&span) {
            Some(s) => BigInt::from(ulong_limited(th, gen, s)?),
            None => with_gen(gen, |m| m.limited_big(&span)),
        };
        let result = int_from_big(lo + off);
        return if width.is_some() { call(th, b, intern("+"), &[result]) } else { Ok(result) };
    }
    let n = big_of(expect_integer(th, lim)?);
    let n = if kernel { n.abs() } else { n };
    if n.is_zero() {
        return if kernel { Ok(float_new(with_gen(gen, |m| m.genrand_real()))) } else { invalid_arg(th, lim) };
    }
    if n.is_negative() {
        return invalid_arg(th, lim);
    }
    let limit = &n - 1;
    Ok(match num_traits::ToPrimitive::to_u64(&limit) {
        Some(l) => int_from_big(BigInt::from(ulong_limited(th, gen, l)?)),
        None => int_from_big(with_gen(gen, |m| m.limited_big(&limit))),
    })
}
fn seed_arg(th: &mut Thread, v: Value) -> R<BigInt> {
    let i = expect_integer(th, v)?;
    Ok(big_of(i))
}
fn r_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Struct, Box::new(Mt::from_seed(&BigInt::zero()))))
}
fn r_marshal_dump(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let Some(mt) = typed::<Mt>(s) else { return Err(th.type_error("uninitialized Random")) };
    // CRuby stores the state as a single integer, least significant word
    // first. Its generator decrements 'left' before drawing the next word.
    let state = int_from_big(BigInt::new(Sign::Plus, mt.st.to_vec()));
    let left = Value::fixnum((N + 1 - mt.idx) as i64);
    let seed = int_from_big(mt.seed.clone());
    Ok(ary_new(vec![state, left, seed]))
}
fn r_marshal_load(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_frozen(th, s)?;
    if !is_array(a[0]) {
        let ty = if a[0].is_nil() { "nil".to_string() } else { class_name(obj_class(a[0])) };
        return Err(th.type_error(format!("wrong argument type {ty} (expected Array)")));
    }
    if !(1..=3).contains(&ary_ref(a[0]).len()) {
        return Err(th.arg_error("wrong dump data"));
    }
    let _scope = root_scope();
    let data = ary_ref(a[0]).to_vec();
    root_all(&data);
    let state = big_of(expect_integer(th, data[0])?);
    let left = if data.len() > 1 { expect_int(th, data[1])? } else { 1 };
    if !(1..=N as i64).contains(&left) {
        return Err(th.arg_error("wrong value"));
    }
    let seed = if data.len() > 2 { big_of(expect_integer(th, data[2])?) } else { BigInt::zero() };
    check_frozen(th, s)?;
    let Some(mt) = typed::<Mt>(s) else { return Err(th.type_error("uninitialized Random")) };
    mt.st.fill(0);
    for (slot, word) in mt.st.iter_mut().zip(state.iter_u32_digits()) {
        *slot = word;
    }
    mt.idx = N + 1 - left as usize;
    mt.seed = seed;
    Ok(s)
}
fn r_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let seed = match a.first() {
        Some(&v) => seed_arg(th, v)?,
        None => new_seed(),
    };
    if let Some(m) = typed::<Mt>(s) {
        *m = Mt::from_seed(&seed);
    }
    Ok(Value::NIL)
}
fn r_bytes(th: &mut Thread, gen: Value, n: Value) -> R {
    let n = expect_int(th, n)?;
    let mut out = random_buffer(th, n)?;
    with_gen(gen, |m| {
        for chunk in out.chunks_mut(4) {
            chunk.copy_from_slice(&m.genrand_int32().to_le_bytes()[..chunk.len()]);
        }
    });
    Ok(str_from_vec(out, ENC_BINARY))
}
pub fn k_srand(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let seed = match a.first() {
        Some(&v) => seed_arg(th, v)?,
        None => new_seed(),
    };
    let old = with_default(|m| std::mem::replace(m, Mt::from_seed(&seed)).seed);
    Ok(int_from_big(old))
}
pub fn init() {
    let c = vm().c.random;
    cdata(c).alloc = Some(r_alloc);
    def_private(c, "initialize", -1, r_init);
    def_private(c, "marshal_dump", 0, r_marshal_dump);
    def_private(c, "marshal_load", 1, r_marshal_load);
    for receiver in [c, singleton_class_of(c).unwrap()] {
        def_private(receiver, "state", 0, |_, s, _, _| {
            let state = with_gen(if is_class(s) { Value::NIL } else { s }, |mt| BigInt::new(Sign::Plus, mt.st.to_vec()));
            Ok(int_from_big(state))
        });
        def_private(receiver, "left", 0, |_, s, _, _| {
            let left = with_gen(if is_class(s) { Value::NIL } else { s }, |mt| N + 1 - mt.idx);
            Ok(Value::fixnum(left as i64))
        });
    }
    def(c, "rand", -1, |th, s, a, _| { check_args(th, a, 0, 1)?; rand_with(th, s, a.first().copied(), false) });
    def(c, "bytes", 1, |th, s, a, _| r_bytes(th, s, a[0]));
    def(c, "seed", 0, |_, s, _, _| Ok(int_from_big(typed::<Mt>(s).map(|m| m.seed.clone()).unwrap_or_default())));
    def(c, "==", 1, |_, s, a, _| Ok(bool_v(match (typed::<Mt>(s), typed::<Mt>(a[0])) { (Some(x), Some(y)) => x.st == y.st && x.idx == y.idx && x.seed == y.seed, _ => false })));
    def_s(c, "rand", -1, |th, _, a, _| { check_args(th, a, 0, 1)?; rand_with(th, Value::NIL, a.first().copied(), false) });
    def_s(c, "random_number", -1, |th, _, a, _| { check_args(th, a, 0, 1)?; rand_with(th, Value::NIL, a.first().copied().filter(|v| !v.is_nil()), false) });
    def(c, "random_number", -1, |th, s, a, _| { check_args(th, a, 0, 1)?; rand_with(th, s, a.first().copied().filter(|v| !v.is_nil()), false) });
    def_s(c, "bytes", 1, |th, _, a, _| r_bytes(th, Value::NIL, a[0]));
    def_s(c, "new_seed", 0, |_, _, _, _| Ok(int_from_big(new_seed())));
    def_s(c, "seed", 0, |_, _, _, _| Ok(int_from_big(with_default(|m| m.seed.clone()))));
    def_s(c, "srand", -1, k_srand);
    // Random.urandom (and so SecureRandom): the OS CSPRNG, never the seeded MT state
    def_s(c, "urandom", 1, |th, _, a, _| {
        let n = expect_int(th, a[0])?;
        os_random(th, n)
    });
    let fmt = define_module_under(c, "Formatter");
    // random.c rand_random_number / rand_range on top of the includer's #bytes
    def(fmt, "random_number", -1, fmt_rand);
    def(fmt, "rand", -1, fmt_rand);
    // random.c: Formatter is included in and extended onto Random's base, so
    // Random.hex / Random.new.alphanumeric work after require "random/formatter"
    include_module(main_thread(), c, fmt).ok();
    extend_object(main_thread(), c, fmt).ok();
}
// Random::Formatter also serves non-MT generators such as SecureRandom.
// Consume only bytes supplied by the receiver. Short reads are errors.
fn fmt_bytes(th: &mut Thread, s: Value, n: usize) -> R {
    let data = call_str(th, s, "bytes", &[int_from_i64(n as i64)])?;
    if !is_string(data) {
        return Err(th.type_error(format!("wrong argument type {} (expected String)", class_name(obj_class(data)))));
    }
    let len = str_bytes(data).len();
    if len != n {
        let problem = if len < n { "short" } else { "long" };
        return Err(th.range_error(format!("random data too {problem} {len}")));
    }
    Ok(data)
}
fn fmt_float(th: &mut Thread, s: Value, excl: bool) -> R<f64> {
    let bytes = str_bytes(fmt_bytes(th, s, 8)?);
    let a = u32::from_ne_bytes(bytes[..4].try_into().unwrap());
    let b = u32::from_ne_bytes(bytes[4..].try_into().unwrap());
    let bits = if excl {
        ((a as u64 >> 5) << 26) | (b as u64 >> 6)
    } else {
        let x = (a as u128) << 32 | b as u128;
        (x * ((1u128 << 53) + 1) >> 64) as u64
    };
    Ok(bits as f64 / (1u64 << 53) as f64)
}
/// Uniform 0..=limit, including limits wider than the host word.
fn fmt_limited(th: &mut Thread, s: Value, limit: &BigInt) -> R<BigInt> {
    let width = limit.bits() as usize;
    if width == 0 {
        return Ok(BigInt::zero());
    }
    if width <= 62 {
        let n = if width <= 32 { 4 } else { 8 };
        let mask = u64::MAX >> (64 - width);
        let max = num_traits::ToPrimitive::to_u64(limit).unwrap();
        loop {
            let bytes = str_bytes(fmt_bytes(th, s, n)?);
            let mut bits = if n == 4 {
                u32::from_ne_bytes(bytes[..].try_into().unwrap()) as u64
            } else {
                u64::from_ne_bytes(bytes[..].try_into().unwrap())
            };
            for _ in 0..(8 * n / width) {
                let draw = bits & mask;
                if draw <= max {
                    return Ok(BigInt::from(draw));
                }
                bits >>= width;
            }
        }
    }
    // random.c uses native-endian 32-bit words, most significant word first.
    let count = width.div_ceil(32);
    let mask = u32::MAX >> (32 * count - width);
    loop {
        let bytes = str_bytes(fmt_bytes(th, s, count * 4)?);
        let mut words: Vec<_> = bytes.chunks_exact(4).rev().map(|w| u32::from_ne_bytes(w.try_into().unwrap())).collect();
        words[count - 1] &= mask;
        let draw = BigInt::new(Sign::Plus, words);
        if &draw <= limit {
            return Ok(draw);
        }
    }
}
fn fmt_rand(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let lim = a.first().copied().unwrap_or(Value::NIL);
    let unit = |th: &mut Thread| Ok(float_new(fmt_float(th, s, true)?));
    if lim.is_nil() {
        return unit(th);
    }
    let (start, bound, excl) = if is_range(lim) {
        let r = rrange(lim);
        let (b, e, excl) = (r.beg, r.end, r.excl);
        if b.is_nil() || e.is_nil() {
            return Err(th.raise(vm().c.range_error, "cannot get the last element of endless range"));
        }
        (Some(b), call(th, e, intern("-"), &[b])?, excl)
    } else {
        (None, lim, true)
    };
    let integer = if is_float(bound) {
        None
    } else if is_integer(bound) {
        Some(bound)
    } else {
        check_funcall(th, bound, sym::TO_INT, &[])?.filter(|v| !v.is_nil())
    };
    let offset = if let Some(i) = integer {
        if !is_integer(i) {
            return Err(raise_conv(th, bound, "Integer"));
        }
        let limit: BigInt = big_of(i) - i32::from(excl);
        if limit.is_negative() {
            return unit(th);
        }
        int_from_big(fmt_limited(th, s, &limit)?)
    } else if is_float(bound) || is_a(bound, vm().c.numeric) {
        let span = float_value(th, bound)?;
        if span < 0.0 || span == 0.0 && excl {
            return unit(th);
        }
        float_new(if span == 0.0 { 0.0 } else { fmt_float(th, s, excl)? * span })
    } else {
        return invalid_arg(th, lim);
    };
    match start {
        None => Ok(offset),
        Some(b) => call(th, b, intern("+"), &[offset]),
    }
}
