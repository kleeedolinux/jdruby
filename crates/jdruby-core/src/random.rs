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
/// n bytes from getrandom(2) (retries EINTR; aborts rather than return weak bytes)
pub(crate) fn os_random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let mut off = 0;
    while off < n {
        let r = unsafe { libc::getrandom(b[off..].as_mut_ptr() as *mut _, n - off, 0) };
        if r < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            panic!("getrandom failed: {}", std::io::Error::last_os_error());
        }
        off += r as usize;
    }
    b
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
        if f == 0.0 && kernel || kernel && f < 1.0 && f.trunc() == 0.0 && false {
            return Ok(float_new(with_gen(gen, |m| m.genrand_real())));
        }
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
        if is_float(b) || is_float(e) {
            let (lo, hi) = (float_value(th, b)?, float_value(th, e)?);
            if hi < lo || excl && hi == lo {
                return if kernel { Ok(Value::NIL) } else { invalid_arg(th, lim) };
            }
            let x = with_gen(gen, |m| if excl { m.genrand_real() } else { m.genrand_real_incl() });
            let span = hi - lo;
            let v = lo + x * span;
            return Ok(float_new(v));
        }
        let lo = big_of(expect_integer(th, b)?);
        let hi = big_of(expect_integer(th, e)?) - if excl { 1 } else { 0 };
        if hi < lo {
            return if kernel { Ok(Value::NIL) } else { invalid_arg(th, lim) };
        }
        let span = &hi - &lo;
        let off = match num_traits::ToPrimitive::to_u64(&span) {
            Some(s) => BigInt::from(ulong_limited(th, gen, s)?),
            None => with_gen(gen, |m| m.limited_big(&span)),
        };
        return Ok(int_from_big(lo + off));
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
    if n < 0 {
        return Err(th.arg_error("negative string size (or size too big)"));
    }
    let mut out = Vec::with_capacity(n as usize);
    with_gen(gen, |m| {
        while out.len() < n as usize {
            let x = m.genrand_int32().to_le_bytes();
            for b in x {
                if out.len() < n as usize {
                    out.push(b);
                }
            }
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
        if n < 0 {
            return Err(th.arg_error("negative string size (or size too big)"));
        }
        Ok(str_from_vec(os_random(n as usize), ENC_BINARY))
    });
    let fmt = define_module_under(c, "Formatter");
    // random.c rand_random_number / rand_range on top of the includer's #bytes
    def(fmt, "random_number", -1, |th, s, a, _| fmt_rand(th, s, a, true));
    def(fmt, "rand", -1, |th, s, a, _| fmt_rand(th, s, a, false));
    // random.c: Formatter is included in and extended onto Random's base, so
    // Random.hex / Random.new.alphanumeric work after require "random/formatter"
    include_module(main_thread(), c, fmt).ok();
    extend_object(main_thread(), c, fmt).ok();
}
fn fmt_u64(th: &mut Thread, s: Value) -> R<u64> {
    let b = call_str(th, s, "bytes", &[Value::fixnum(8)])?;
    let b = str_bytes(b);
    let mut x = [0u8; 8];
    for (i, c) in b.iter().take(8).enumerate() {
        x[i] = *c;
    }
    Ok(u64::from_le_bytes(x))
}
fn fmt_float(th: &mut Thread, s: Value) -> R<f64> {
    Ok((fmt_u64(th, s)? >> 11) as f64 / (1u64 << 53) as f64)
}
fn fmt_int_below(th: &mut Thread, s: Value, n: u64) -> R<u64> {
    if n == 0 {
        return Ok(0);
    }
    let zone = u64::MAX - (u64::MAX % n);
    loop {
        let x = fmt_u64(th, s)?;
        if x < zone {
            return Ok(x % n);
        }
    }
}
fn fmt_rand(th: &mut Thread, s: Value, a: &[Value], number: bool) -> R {
    check_args(th, a, 0, 1)?;
    let lim = a.first().copied().unwrap_or(Value::NIL);
    if lim.is_nil() {
        return Ok(float_new(fmt_float(th, s)?));
    }
    if lim.is_fixnum() {
        let n = lim.as_fixnum();
        if n <= 0 {
            if number {
                return Ok(float_new(fmt_float(th, s)?));
            }
            return Err(th.arg_error(format!("invalid argument - {}", n)));
        }
        return Ok(Value::fixnum(fmt_int_below(th, s, n as u64)? as i64));
    }
    if is_float(lim) {
        let f = float_val(lim);
        if f <= 0.0 {
            if number {
                return Ok(float_new(fmt_float(th, s)?));
            }
            return Err(th.arg_error(format!("invalid argument - {}", f)));
        }
        return Ok(float_new(fmt_float(th, s)? * f));
    }
    if is_a(lim, vm().c.range) {
        let b = call_str(th, lim, "begin", &[])?;
        let e = call_str(th, lim, "end", &[])?;
        let excl = call_str(th, lim, "exclude_end?", &[])?.truthy();
        if b.is_fixnum() && e.is_fixnum() {
            let (lo, hi) = (b.as_fixnum(), e.as_fixnum() - if excl { 1 } else { 0 });
            if hi < lo {
                return Ok(Value::NIL);
            }
            return Ok(Value::fixnum(lo + fmt_int_below(th, s, (hi - lo + 1) as u64)? as i64));
        }
        let (lo, hi) = (expect_f64(th, b)?, expect_f64(th, e)?);
        return Ok(float_new(lo + fmt_float(th, s)? * (hi - lo)));
    }
    if is_bignum(lim) {
        let x = call_str(th, lim, "to_f", &[])?;
        let f = float_val(x);
        let r = float_new(fmt_float(th, s)? * f);
        return call_str(th, r, "to_i", &[]);
    }
    let n = expect_int(th, lim)?;
    fmt_rand(th, s, &[Value::fixnum(n)], number)
}
