//! Marshal format 4.8 (dump/load of core types, plain objects, Structs, user hooks).
use crate::util::*;
use jdruby_runtime::*;
use crate::regexp::is_regexp;
use num_bigint::{BigInt, Sign};

struct Dumper {
    out: Vec<u8>,
    syms: Vec<Value>,
    objs: Vec<Value>,
    depth: i64,
}
impl Dumper {
    fn byte(&mut self, b: u8) {
        self.out.push(b);
    }
    fn long(&mut self, x: i64) {
        if x == 0 {
            self.out.push(0);
        } else if 0 < x && x < 123 {
            self.out.push((x + 5) as u8);
        } else if -124 < x && x < 0 {
            self.out.push(((x - 5) & 0xff) as u8);
        } else {
            let mut buf = Vec::new();
            let mut v = x;
            for _ in 0..8 {
                buf.push((v & 0xff) as u8);
                v >>= 8;
                if x >= 0 && v == 0 || x < 0 && v == -1 {
                    break;
                }
            }
            let n = buf.len() as i8;
            self.out.push(if x < 0 { (-n) as u8 } else { n as u8 });
            self.out.extend(buf);
        }
    }
    fn bytes(&mut self, b: &[u8]) {
        self.long(b.len() as i64);
        self.out.extend_from_slice(b);
    }
    fn symbol(&mut self, s: Value) {
        if let Some(i) = self.syms.iter().position(|&x| x == s) {
            self.byte(b';');
            self.long(i as i64);
            return;
        }
        self.syms.push(s);
        let b = sym_bytes(s).to_vec();
        // marshal.c w_symbol + w_encoding: binary symbols carry no encoding, others
        // than UTF-8 (UTF-16, EUC-JP...) the "encoding" ivar with their name
        let se = if b.is_ascii() { None } else { sym_enc(s) };
        if b.is_ascii() || se == Some(ENC_BINARY) {
            self.byte(b':');
            self.bytes(&b);
        } else if let Some(e) = se.filter(|&e| e != ENC_UTF8 && e != ENC_ASCII) {
            self.byte(b'I');
            self.byte(b':');
            self.bytes(&b);
            self.long(1);
            self.symbol(intern("encoding"));
            let name = crate::string::enc_info(e).name.as_bytes().to_vec();
            // the name is an object of the stream (it takes an object-table index)
            self.objs.push(Value::NIL);
            self.byte(b'"');
            self.bytes(&name);
        } else {
            self.byte(b'I');
            self.byte(b':');
            self.bytes(&b);
            self.long(1);
            self.symbol(intern("E"));
            self.byte(b'T');
        }
    }
    fn remember(&mut self, v: Value) -> bool {
        if let Some(i) = self.objs.iter().position(|&x| x == v) {
            self.byte(b'@');
            self.long(i as i64);
            return true;
        }
        self.objs.push(v);
        false
    }
}
fn float_repr(d: f64) -> String {
    if d.is_nan() {
        return "nan".into();
    }
    if d.is_infinite() {
        return if d > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let e = format!("{:e}", d.abs());
    let (mant, exp) = e.split_once('e').unwrap();
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let decpt = exp.parse::<i32>().unwrap() + 1;
    let digs = digits.len() as i32;
    let mut out = String::new();
    if d < 0.0 {
        out.push('-');
    }
    if decpt < -3 || decpt > digs {
        out.push_str(&digits[..1]);
        if digs > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!("e{}", decpt - 1));
    } else if decpt > 0 {
        out.push_str(&digits[..decpt as usize]);
        if digs > decpt {
            out.push('.');
            out.push_str(&digits[decpt as usize..]);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    }
    out
}
fn enc_ivar(d: &mut Dumper, v: Value) -> usize {
    match str_enc(v) {
        ENC_BINARY => 0,
        _ => {
            let _ = d;
            1
        }
    }
}
fn write_enc(d: &mut Dumper, v: Value) {
    match str_enc(v) {
        ENC_UTF8 => {
            d.symbol(intern("E"));
            d.byte(b'T');
        }
        ENC_ASCII => {
            d.symbol(intern("E"));
            d.byte(b'F');
        }
        ENC_BINARY => {}
        i => {
            // Any other encoding: CRuby writes `:encoding "<name>"` (the name is a raw
            // String without ivars).
            if let Some(info) = crate::string::ENCODINGS.get(i as usize) {
                d.symbol(intern("encoding"));
                d.objs.push(Value::UNDEF); // CRuby counts the name String as an object
                d.byte(b'"');
                d.bytes(info.name.as_bytes());
            }
        }
    }
}
fn class_path(th: &mut Thread, c: Value) -> R<Value> {
    match class_name_opt(c) {
        Some(n) if !n.starts_with("#<") => Ok(intern(&n)),
        _ => {
            let s = inspect_str(th, c)?;
            let kind = if is_module(c) { "module" } else { "class" };
            Err(th.type_error(format!("can't dump anonymous {} {}", kind, s)))
        }
    }
}
/// The ivar list after the body of an "I" record (count, then name/value pairs).
fn dump_ivars(th: &mut Thread, d: &mut Dumper, ivs: Vec<(Value, Value)>) -> R<()> {
    if ivs.is_empty() {
        return Ok(());
    }
    d.long(ivs.len() as i64);
    for (k, x) in ivs {
        d.symbol(k);
        dump(th, d, x)?;
    }
    Ok(())
}
fn user_ivars(v: Value) -> Vec<(Value, Value)> {
    ivar_list(v).into_iter().filter(|(k, _)| sym_bytes(*k).first() == Some(&b'@')).collect()
}
/// CRuby w_extended: modules an object was extended with are written as 'e' records
/// (nearest first) before its type byte; a singleton class with its own methods cannot
/// be dumped when `check` is set ("singleton can't be dumped").
fn extended(th: &mut Thread, d: &mut Dumper, v: Value, check: bool) -> R<()> {
    if !v.is_heap() || is_class_or_module(v) {
        return Ok(());
    }
    let sc = class_of(v);
    if !sc.is_heap() || !cdata(sc).singleton {
        return Ok(());
    }
    if check {
        let own = call_str(th, v, "singleton_methods", &[Value::FALSE])?;
        // (compat9) CRuby w_extended: also a singleton class holding instance variables
        if (is_array(own) && !ary_ref(own).is_empty()) || !user_ivars(sc).is_empty() {
            return Err(th.type_error("singleton can't be dumped"));
        }
    }
    let anc = call_str(th, sc, "ancestors", &[])?;
    let base = call_str(th, obj_class(v), "ancestors", &[])?;
    let first = if is_array(base) { ary_ref(base).first().copied() } else { None };
    let mods: Vec<Value> = if is_array(anc) { ary_ref(anc).iter().skip(1).copied().take_while(|&m| Some(m) != first).collect() } else { vec![] };
    for m in mods {
        // CRuby w_extended words an anonymous module as a class
        if class_name_opt(m).is_none_or(|n| n.starts_with("#<")) {
            let s = inspect_str(th, m)?;
            return Err(th.type_error(format!("can't dump anonymous class {}", s)));
        }
        let p = class_path(th, m)?;
        d.byte(b'e');
        d.symbol(p);
    }
    Ok(())
}
fn dump(th: &mut Thread, d: &mut Dumper, v: Value) -> R<()> {
    if d.depth == 0 {
        return Err(th.arg_error("exceed depth limit"));
    }
    d.depth -= 1;
    let r = dump_inner(th, d, v);
    d.depth += 1;
    r
}
fn dump_inner(th: &mut Thread, d: &mut Dumper, v: Value) -> R<()> {
    if v.is_nil() {
        d.byte(b'0');
        return Ok(());
    }
    if v == Value::TRUE {
        d.byte(b'T');
        return Ok(());
    }
    if v == Value::FALSE {
        d.byte(b'F');
        return Ok(());
    }
    if v.is_fixnum() {
        let x = v.as_fixnum();
        if (-(1i64 << 30)..(1i64 << 30)).contains(&x) {
            d.byte(b'i');
            d.long(x);
            return Ok(());
        }
    }
    if v.is_static_sym() || is_kind(v, Kind::Symbol) {
        d.symbol(v);
        return Ok(());
    }
    if d.remember(v) {
        return Ok(());
    }
    if is_integer(v) {
        let x = big_of(v);
        d.byte(b'l');
        d.byte(if x.sign() == Sign::Minus { b'-' } else { b'+' });
        let (_, mut b) = x.to_bytes_le();
        if b.len() % 2 == 1 {
            b.push(0);
        }
        d.long((b.len() / 2) as i64);
        d.out.extend(b);
        return Ok(());
    }
    if is_float(v) {
        d.byte(b'f');
        let s = float_repr(float_val(v));
        d.bytes(s.as_bytes());
        return Ok(());
    }
    let cls = obj_class(v);
    // user hooks
    if !is_class_or_module(v) && respond_to(v, intern("marshal_dump"), true) {
        let data = call_str(th, v, "marshal_dump", &[])?;
        extended(th, d, v, false)?;
        d.byte(b'U');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        return dump(th, d, data);
    }
    if !is_class_or_module(v) && respond_to(v, intern("_dump"), true) {
        let s = call_str(th, v, "_dump", &[Value::fixnum(-1)])?;
        let s = expect_str(th, s)?;
        // the returned String's encoding and instance variables travel with it
        // (all of them: Time#_dump keeps sub-microseconds in nano_num/nano_den, no @)
        let mut sivs = ivar_list(s);
        // compat9: a Time's own @ivars go first (marshal.c time_mdump copies them)
        if const_get_own(vm().c.object, intern("Time")).is_some_and(|tc| is_a(v, tc)) {
            let mut own = user_ivars(v);
            own.retain(|(k, _)| !sivs.iter().any(|(x, _)| x == k));
            own.extend(sivs);
            sivs = own;
        }
        for k in ["nano_num", "nano_den", "offset", "zone"] {
            if ivar_defined(s, intern(k)) {
                sivs.push((intern(k), ivar_get(s, intern(k))));
            }
        }
        let n = enc_ivar(d, s) + sivs.len();
        if n > 0 {
            d.byte(b'I');
        }
        d.byte(b'u');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        d.bytes(&rstr(s).s.clone());
        if n > 0 {
            d.long(n as i64);
            write_enc(d, s);
            // marshal.c: the ivar values are entered in the object table before the
            // object itself (its _load result is registered after reading them)
            let me = d.objs.pop();
            for (k, x) in sivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
            if let Some(me) = me {
                d.objs.push(me);
            }
        }
        return Ok(());
    }
    let ivs = if is_kind(v, Kind::Object) { vec![] } else { user_ivars(v) };
    let uclass = |th: &mut Thread, d: &mut Dumper, base: Value| -> R<()> {
        extended(th, d, v, true)?;
        if cls != base {
            d.byte(b'C');
            let cp = class_path(th, cls)?;
            d.symbol(cp);
        }
        Ok(())
    };
    if is_string(v) {
        let n = enc_ivar(d, v) + ivs.len();
        if n > 0 {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.string)?;
        d.byte(b'"');
        d.bytes(&rstr(v).s.clone());
        if n > 0 {
            d.long(n as i64);
            write_enc(d, v);
            for (k, x) in ivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
        }
        return Ok(());
    }
    if is_regexp(v) {
        let src = call_str(th, v, "source", &[])?;
        let ov = call_str(th, v, "options", &[])?;
        let opts = expect_int(th, ov)?;
        // marshal.c w_encoding with the Regexp's own encoding: binary -> none,
        // UTF-8 -> E true, US-ASCII -> E false, others -> encoding "<name>"
        let ev = call_str(th, v, "encoding", &[])?;
        let en = call_str(th, ev, "name", &[])?;
        let en = str_lossy(en);
        let nenc = usize::from(en != "ASCII-8BIT");
        let n = nenc + ivs.len();
        if n > 0 {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.regexp)?;
        d.byte(b'/');
        // compat9: the source bytes in the regexp's own encoding (UTF-16/32 keep theirs)
        let src = if !matches!(en.as_str(), "ASCII-8BIT" | "UTF-8" | "US-ASCII") && crate::string::enc_index_by_name(&en).is_some() {
            call_str(th, src, "encode", &[str_from(en.clone())]).unwrap_or(src)
        } else {
            src
        };
        d.bytes(&rstr(src).s.clone());
        d.byte((opts & 0xff) as u8);
        if n > 0 {
            d.long(n as i64);
            match en.as_str() {
                "ASCII-8BIT" => {}
                "UTF-8" | "US-ASCII" => {
                    d.symbol(intern("E"));
                    d.byte(if en == "UTF-8" { b'T' } else { b'F' });
                }
                _ => {
                    d.symbol(intern("encoding"));
                    d.byte(b'"');
                    d.bytes(en.as_bytes());
                    d.objs.push(Value::UNDEF); // the name String counts as an object
                }
            }
            for (k, x) in ivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
        }
        return Ok(());
    }
    if is_array(v) {
        if !ivs.is_empty() {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.array)?;
        d.byte(b'[');
        let items = ary_ref(v).clone();
        d.long(items.len() as i64);
        for x in items {
            dump(th, d, x)?;
        }
        if !ivs.is_empty() {
            d.long(ivs.len() as i64);
            for (k, x) in ivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
        }
        return Ok(());
    }
    if is_hash(v) {
        if rhash(v).h.default_proc.truthy() {
            return Err(th.type_error("can't dump hash with default proc"));
        }
        if !ivs.is_empty() {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.hash)?;
        // marshal.c w_object: a compare_by_identity Hash is wrapped in "C:Hash"
        // (after the subclass wrapper, if any)
        if rhash(v).h.cmp_id {
            d.byte(b'C');
            d.symbol(intern("Hash"));
        }
        let def = rhash(v).h.default;
        d.byte(if def.is_nil() { b'{' } else { b'}' });
        let pairs = hash_pairs(v);
        d.long(pairs.len() as i64);
        for (k, x) in pairs {
            dump(th, d, k)?;
            dump(th, d, x)?;
        }
        if !def.is_nil() {
            dump(th, d, def)?;
        }
        dump_ivars(th, d, ivs)?;
        return Ok(());
    }
    if is_class(v) && !cdata(v).singleton || is_module(v) {
        let n = class_path(th, v)?;
        let nb = sym_bytes(n).to_vec();
        // a non-ASCII name is written as an "I" String with its encoding (E true)
        let wide = !nb.is_ascii();
        if wide {
            d.byte(b'I');
        }
        d.byte(if is_module(v) { b'm' } else { b'c' });
        d.bytes(&nb);
        if wide {
            d.long(1);
            d.symbol(intern("E"));
            d.byte(b'T');
        }
        return Ok(());
    }
    if is_range(v) {
        let r = rrange(v);
        let (b, e, x) = (r.beg, r.end, r.excl);
        // compat9: an anonymous Range subclass cannot be dumped (CRuby TypeError); a named
        // one is still written as Range (the loader builds Ranges only)
        class_path(th, cls)?;
        d.byte(b'o');
        d.symbol(intern("Range"));
        d.long(3);
        d.symbol(intern("excl"));
        dump(th, d, bool_v(x))?;
        d.symbol(intern("begin"));
        dump(th, d, b)?;
        d.symbol(intern("end"));
        dump(th, d, e)?;
        return Ok(());
    }
    if is_a(v, vm().c.rational) || is_a(v, vm().c.complex) {
        let pair = if is_a(v, vm().c.rational) {
            vec![call_str(th, v, "numerator", &[])?, call_str(th, v, "denominator", &[])?]
        } else {
            vec![call_str(th, v, "real", &[])?, call_str(th, v, "imaginary", &[])?]
        };
        d.byte(b'U');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        return dump(th, d, ary_new(pair));
    }
    if is_a(v, vm().c.struct_) || is_a(v, crate::struct_::data_class()) {
        let sivs = user_ivars(v);
        if !sivs.is_empty() {
            d.byte(b'I');
        }
        extended(th, d, v, true)?;
        d.byte(b'S');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        let ms = call_str(th, v, "members", &[])?;
        let vals = call_str(th, v, if is_a(v, vm().c.struct_) { "to_a" } else { "deconstruct" }, &[])?;
        let ms = ary_ref(ms).clone();
        let vals = ary_ref(vals).clone();
        d.long(ms.len() as i64);
        for (m, x) in ms.into_iter().zip(vals) {
            d.symbol(m);
            dump(th, d, x)?;
        }
        dump_ivars(th, d, sivs)?;
        return Ok(());
    }
    if is_kind(v, Kind::Object) || is_exception(v) {
        if is_a(v, vm().c.set) {
            // Ruby 4 core Set: dumped as an object with a @hash ivar
            let h = ivar_get(v, intern("__h"));
            d.byte(b'o');
            d.symbol(intern("Set"));
            d.long(1);
            d.symbol(intern("@hash"));
            d.objs.push(h);
            d.byte(b'}');
            let keys: Vec<Value> = if is_hash(h) { hash_pairs(h).into_iter().map(|p| p.0).collect() } else { vec![] };
            d.long(keys.len() as i64);
            for k in keys {
                dump(th, d, k)?;
                d.byte(b'T');
            }
            d.byte(b'F');
            return Ok(());
        }
        // Thread::Mutex / Queue / ConditionVariable are C data in CRuby: not dumpable
        for n in ["Mutex", "Queue", "ConditionVariable"] {
            if let Some(k) = const_get_own(vm().c.thread, intern(n)) {
                if is_class(k) && call_str(th, v, "is_a?", &[k])?.truthy() {
                    // thread_sync.c: Queue/SizedQueue/ConditionVariable define marshal_dump
                    // raising "can't dump"; Mutex has no dumper at all
                    let msg = if n == "Mutex" { format!("no _dump_data is defined for class {}", class_name(cls)) } else { format!("can't dump {}", class_name(cls)) };
                    return Err(th.type_error(msg));
                }
            }
        }
        extended(th, d, v, true)?;
        d.byte(b'o');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        let mut ivs: Vec<(Value, Value)> = ivar_list(v).into_iter().filter(|(k, _)| sym_bytes(*k).first() == Some(&b'@') || is_exception(v)).collect();
        if is_exception(v) {
            let msg = ivar_get(v, sym::IV_MESG);
            let bt = ivar_get(v, sym::IV_BT);
            ivs.retain(|(k, _)| sym_bytes(*k).first() == Some(&b'@'));
            ivs.insert(0, (intern("bt"), bt));
            ivs.insert(0, (intern("mesg"), msg));
        }
        d.long(ivs.len() as i64);
        for (k, x) in ivs {
            d.symbol(k);
            dump(th, d, x)?;
        }
        return Ok(());
    }
    let s = class_name(cls);
    Err(th.type_error(format!("no _dump_data is defined for class {}", s)))
}

/// marshal.c load_mantissa: `buf` = "\0" + big-endian 32-bit groups of extra mantissa
/// bits that old dumps append after the decimal text (DECIMAL_MANT 37, MANT_BITS 32).
fn load_mantissa(d: f64, buf: &[u8]) -> f64 {
    const DECIMAL_MANT: i32 = 53 - 16;
    const MANT_BITS: i64 = 32;
    if buf.len() < 2 || buf[0] != 0 {
        return d;
    }
    let mut p = &buf[1..];
    let mut len = p.len() as i64;
    let neg = d < 0.0;
    let (fr, e) = frexp(d.abs());
    let mut x = (fr * 2f64.powi(DECIMAL_MANT)).trunc();
    let mut dig: i64 = 0;
    loop {
        let take = len.clamp(1, 4) as usize;
        let mut m: u64 = 0;
        for &c in &p[..take.min(p.len())] {
            m = (m << 8) | c as u64;
        }
        p = &p[take.min(p.len())..];
        dig -= if len < MANT_BITS / 8 { 8 * len } else { MANT_BITS };
        x += m as f64 * 2f64.powi(dig as i32);
        len -= MANT_BITS / 8;
        if len <= 0 {
            break;
        }
    }
    let r = x * 2f64.powi(e - DECIMAL_MANT);
    if neg { -r } else { r }
}
fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        // subnormal: scale up first
        let (f, e) = frexp(x * 2f64.powi(64));
        return (f, e - 64);
    }
    let e = exp - 1022;
    let f = f64::from_bits((bits & !(0x7ff << 52)) | (1022u64 << 52));
    (f, e)
}

struct Loader {
    b: Vec<u8>,
    pos: usize,
    syms: Vec<Value>,
    objs: Vec<Value>,
    proc_: Value,
    freeze: bool,
    /// The stream being read (nil for a String source): bytes are pulled from it only as
    /// they are needed, like marshal.c r_byte/r_bytes (getbyte / read(n)), so one object
    /// can be read from a pipe that stays open (parallel gem workers, rubocop).
    io: Value,
}
impl Loader {
    /// Makes `n` more bytes available at `pos` (from the stream, if any).
    fn need(&mut self, th: &mut Thread, n: usize) -> R<()> {
        while self.b.len() < self.pos + n {
            if self.io.is_nil() {
                return Err(th.arg_error("marshal data too short"));
            }
            let want = self.pos + n - self.b.len();
            let chunk = call_str(th, self.io, "read", &[Value::fixnum(want as i64)])?;
            if !is_string(chunk) || rstr(chunk).s.is_empty() {
                return Err(th.raise(vm().c.eof_error, "end of file reached"));
            }
            let c = rstr(chunk).s.clone();
            self.b.extend_from_slice(&c);
        }
        Ok(())
    }
    fn byte(&mut self, th: &mut Thread) -> R<u8> {
        self.need(th, 1)?;
        let c = self.b[self.pos];
        self.pos += 1;
        Ok(c)
    }
    fn long(&mut self, th: &mut Thread) -> R<i64> {
        let c = self.byte(th)? as i8 as i64;
        if c == 0 {
            return Ok(0);
        }
        if c > 4 {
            return Ok(c - 5);
        }
        if c < -4 {
            return Ok(c + 5);
        }
        let n = c.unsigned_abs() as usize;
        let mut x: i64 = 0;
        for i in 0..n {
            x |= (self.byte(th)? as i64) << (8 * i);
        }
        if c < 0 {
            x -= 1i64 << (8 * n);
        }
        Ok(x)
    }
    fn bytes(&mut self, th: &mut Thread) -> R<Vec<u8>> {
        let n = self.long(th)? as usize;
        self.need(th, n)?;
        let v = self.b[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(v)
    }
    fn symbol(&mut self, th: &mut Thread) -> R<Value> {
        let c = self.byte(th)?;
        self.symbol_body(th, c)
    }
    fn symbol_body(&mut self, th: &mut Thread, c: u8) -> R<Value> {
        match c {
            b':' => {
                // no encoding ivar: a non-ASCII name is ASCII-8BIT (marshal.c r_symreal)
                let b = self.bytes(th)?;
                let s = intern_bytes_enc(&b, if b.is_ascii() { ENC_UTF8 } else { ENC_BINARY });
                self.syms.push(s);
                Ok(s)
            }
            b';' => {
                let i = self.long(th)? as usize;
                self.syms.get(i).copied().ok_or_else(|| th.arg_error("bad symbol"))
            }
            b'I' => {
                let c2 = self.byte(th)?;
                let s = self.symbol_body(th, c2)?;
                let idx = self.syms.len().saturating_sub(1);
                let n = self.long(th)?;
                let mut enc = None;
                for _ in 0..n {
                    let k = self.symbol(th)?;
                    let x = self.load(th)?;
                    match sym_bytes(k) {
                        b"E" => enc = Some(if x.truthy() { ENC_UTF8 } else { ENC_ASCII }),
                        b"encoding" if is_string(x) => enc = crate::string::enc_index_by_name(&str_lossy(x)),
                        _ => {}
                    }
                }
                match enc {
                    Some(e) if c2 == b':' => {
                        let s2 = intern_bytes_enc(sym_bytes(s), e);
                        if let Some(slot) = self.syms.get_mut(idx) {
                            *slot = s2;
                        }
                        Ok(s2)
                    }
                    _ => Ok(s),
                }
            }
            _ => Err(th.arg_error(format!("dump format error for symbol(0x{:x})", c))),
        }
    }
    fn reg(&mut self, v: Value) -> usize {
        root(v);
        self.objs.push(v);
        self.objs.len() - 1
    }
    fn post(&mut self, th: &mut Thread, v: Value) -> R {
        // CRuby r_leave: freeze: true dedups plain Strings (rb_str_to_interned_str)
        let v = if self.freeze && is_string(v) && obj_class(v) == vm().c.string {
            call_str(th, v, "-@", &[])?
        } else if self.freeze && !is_class_or_module(v) {
            freeze(v)
        } else {
            v
        };
        if self.proc_.truthy() {
            return call_proc(th, self.proc_, &[v], Value::NIL);
        }
        Ok(v)
    }
    fn load(&mut self, th: &mut Thread) -> R {
        let c = self.byte(th)?;
        self.load_body(th, c, None)
    }
    fn set_ivars(&mut self, th: &mut Thread, v: Value) -> R<Value> {
        let mut v = v;
        let n = self.long(th)?;
        for _ in 0..n {
            let k = self.symbol(th)?;
            let x = self.load(th)?;
            let kb = sym_bytes(k).to_vec();
            if is_string(v) || is_regexp(v) {
                if kb == b"E" || kb == b"encoding" {
                    let enc = if kb == b"E" { if x.truthy() { "UTF-8".to_string() } else { "US-ASCII".to_string() } } else { str_lossy(x) };
                    let ev = str_from(enc);
                    if is_string(v) {
                        call_str(th, v, "force_encoding", &[ev])?;
                    } else if kb == b"encoding" {
                        // compat9: a Regexp in another encoding (UTF-16/32...): rebuild it from
                        // its source bytes in that encoding (marshal.c r_object TYPE_REGEXP)
                        let src = call_str(th, v, "source", &[])?;
                        let src = call_str(th, src, "b", &[])?;
                        call_str(th, src, "force_encoding", &[ev])?;
                        let opts = call_str(th, v, "options", &[])?;
                        let cls = obj_class(v);
                        let v2 = call_str(th, vm().c.regexp, "new", &[src, opts])?;
                        hdr(v2).class = cls;
                        root(v2);
                        for o in self.objs.iter_mut() {
                            if *o == v {
                                *o = v2;
                            }
                        }
                        v = v2;
                    }
                    continue;
                }
            }
            if kb.first() == Some(&b'@') {
                ivar_set_raw(v, k, x);
            }
        }
        Ok(v)
    }
    fn path(&mut self, th: &mut Thread, name: &[u8]) -> R {
        let s = str_from(String::from_utf8_lossy(name).into_owned());
        let obj = vm().c.object;
        match call_str(th, obj, "const_get", &[s]) {
            Ok(c) => Ok(c),
            Err(_) => {
                th.clear_pending();
                Err(th.arg_error(format!("undefined class/module {}", String::from_utf8_lossy(name))))
            }
        }
    }
    fn load_body(&mut self, th: &mut Thread, c: u8, ucls: Option<Value>) -> R {
        let v = match c {
            b'0' => Value::NIL,
            b'T' => Value::TRUE,
            b'F' => Value::FALSE,
            b'i' => {
                let x = self.long(th)?;
                fix(x)
            }
            b':' | b';' => return self.symbol_body(th, c),
            b'@' => {
                let i = self.long(th)? as usize;
                return self.objs.get(i).copied().ok_or_else(|| th.arg_error("dump format error (unlinked)"));
            }
            b'I' => {
                let c2 = self.byte(th)?;
                if c2 == b':' {
                    self.pos -= 1;
                    let s = self.symbol_body(th, b'I');
                    return s;
                }
                if c2 == b'u' {
                    // CRuby r_object: the ivars of an _dump String are set on it before
                    // _load (Time keeps nano_num/nano_den/offset there, no @)
                    let n = self.symbol(th)?;
                    let k = self.path(th, sym_bytes(n))?;
                    let b = self.bytes(th)?;
                    let s = str_from_vec(b, ENC_BINARY);
                    root(s);
                    let cnt = self.long(th)?;
                    for _ in 0..cnt {
                        let nm = self.symbol(th)?;
                        let x = self.load(th)?;
                        let kb = sym_bytes(nm).to_vec();
                        if kb == b"E" || kb == b"encoding" {
                            let enc = if kb == b"E" { if x.truthy() { "UTF-8".to_string() } else { "US-ASCII".to_string() } } else { str_lossy(x) };
                            call_str(th, s, "force_encoding", &[str_from(enc)])?;
                        } else {
                            ivar_set_raw(s, nm, x);
                        }
                    }
                    let o = call_str(th, k, "_load", &[s])?;
                    // compat9: Time's @ivars travel on the _dump String (marshal.c time_mload)
                    if const_get_own(vm().c.object, intern("Time")).is_some_and(|tc| is_a(o, tc)) {
                        for (nm, x) in user_ivars(s) {
                            ivar_set_raw(o, nm, x);
                        }
                    }
                    self.reg(o);
                    return self.post(th, o);
                }
                let v = self.load_body_raw(th, c2, ucls)?;
                let v = self.set_ivars(th, v)?;
                return self.post(th, v);
            }
            _ => self.load_body_raw(th, c, ucls)?,
        };
        // a String/Regexp without the 'I' wrapper (binary encoding) and a bare _dump object
        // leave here too (freeze:, proc; compat7: core/marshal/load_spec "# encoding: binary")
        if matches!(c, b'0' | b'T' | b'F' | b'i' | b'"' | b'/' | b'u') {
            return self.post(th, v);
        }
        Ok(v)
    }
    fn load_body_raw(&mut self, th: &mut Thread, c: u8, ucls: Option<Value>) -> R {
        match c {
            b'"' => {
                let b = self.bytes(th)?;
                let s = str_from_vec(b, ENC_BINARY);
                if let Some(k) = ucls {
                    hdr(s).class = k;
                }
                self.reg(s);
                Ok(s)
            }
            b'l' => {
                let sign = self.byte(th)?;
                let n = self.long(th)? as usize * 2;
                self.need(th, n)?;
                let x = BigInt::from_bytes_le(if sign == b'-' { Sign::Minus } else { Sign::Plus }, &self.b[self.pos..self.pos + n]);
                self.pos += n;
                let v = int_from_big(x);
                self.reg(v);
                self.post(th, v)
            }
            b'f' => {
                let b = self.bytes(th)?;
                // old dumps (1.8) append "\0" + mantissa bytes after the decimal text:
                // marshal.c r_object TYPE_FLOAT reads with strtod, which stops there
                let (txt, tail) = match b.iter().position(|&c| c == 0) {
                    Some(i) => (&b[..i], &b[i..]),
                    None => (&b[..], &b[b.len()..]),
                };
                let s = String::from_utf8_lossy(txt).into_owned();
                let f = match s.as_str() {
                    "nan" => f64::NAN,
                    "inf" => f64::INFINITY,
                    "-inf" => f64::NEG_INFINITY,
                    _ => load_mantissa(s.parse::<f64>().unwrap_or(0.0), tail),
                };
                let v = float_new(f);
                self.reg(v);
                self.post(th, v)
            }
            b'[' => {
                let n = self.long(th)?;
                let a = ary_new(vec![]);
                if let Some(k) = ucls {
                    hdr(a).class = k;
                }
                self.reg(a);
                for _ in 0..n {
                    let x = self.load(th)?;
                    ary_push(a, x);
                }
                self.post(th, a)
            }
            b'{' | b'}' => {
                let n = self.long(th)?;
                let h = hash_new();
                if let Some(k) = ucls {
                    hdr(h).class = k;
                }
                self.reg(h);
                for _ in 0..n {
                    let k = self.load(th)?;
                    let x = self.load(th)?;
                    hash_set(th, h, k, x)?;
                }
                if c == b'}' {
                    let dv = self.load(th)?;
                    hash_set_default(h, dv);
                }
                self.post(th, h)
            }
            b'/' => {
                let src = self.bytes(th)?;
                let opts = self.byte(th)? as i64;
                let r = crate::regexp::regexp_new(th, &src, opts)?;
                // compat9: a 'C' record (Regexp subclass) keeps its class
                if let Some(k) = ucls {
                    hdr(r).class = k;
                }
                self.reg(r);
                Ok(r)
            }
            b'c' | b'm' | b'M' => {
                let n = self.bytes(th)?;
                let k = self.path(th, &n)?;
                // marshal.c path2class / path2module
                let is_cls = is_class(k);
                if (c == b'c' && !is_cls) || (c == b'm' && (is_cls || !is_class_or_module(k))) {
                    let what = if c == b'c' { "class" } else { "module" };
                    return Err(th.arg_error(format!("{} does not refer to {}", String::from_utf8_lossy(&n), what)));
                }
                self.reg(k);
                self.post(th, k)
            }
            b'C' => {
                let n = self.symbol(th)?;
                let mut k = self.path(th, sym_bytes(n))?;
                let mut c2 = self.byte(th)?;
                // "C:Hash" (alone or inside a subclass wrapper) = compare_by_identity Hash
                let mut by_id = false;
                if c2 == b'C' {
                    let n2 = self.symbol(th)?;
                    let k2 = self.path(th, sym_bytes(n2))?;
                    if k2 == vm().c.hash {
                        by_id = true;
                    } else {
                        k = k2;
                    }
                    c2 = self.byte(th)?;
                } else if k == vm().c.hash && (c2 == b'{' || c2 == b'}') {
                    by_id = true;
                }
                let v = self.load_body_raw(th, c2, Some(k))?;
                // (not for a Hash already frozen by freeze: true: rehashing needs hash_set)
                if by_id && is_hash(v) && !rhash(v).h.cmp_id && !is_frozen(v) {
                    rhash(v).h.cmp_id = true;
                    hash_rehash(th, v)?;
                }
                Ok(v)
            }
            b'o' => {
                let n = self.symbol(th)?;
                let nb = sym_bytes(n).to_vec();
                if nb == b"Range" {
                    let idx = self.reg(Value::NIL);
                    let cnt = self.long(th)?;
                    let (mut b, mut e, mut x) = (Value::NIL, Value::NIL, false);
                    for _ in 0..cnt {
                        let k = self.symbol(th)?;
                        let val = self.load(th)?;
                        match sym_str(k) {
                            "begin" => b = val,
                            "end" => e = val,
                            "excl" => x = val.truthy(),
                            _ => {}
                        }
                    }
                    let r = range_new(b, e, x);
                    root(r);
                    self.objs[idx] = r;
                    return self.post(th, r);
                }
                let k = self.path(th, &nb)?;
                if k == vm().c.set {
                    let idx = self.reg(Value::NIL);
                    let cnt = self.long(th)?;
                    let mut h = Value::NIL;
                    for _ in 0..cnt {
                        self.symbol(th)?;
                        h = self.load(th)?;
                    }
                    let keys = if is_hash(h) { hash_pairs(h).into_iter().map(|p| p.0).collect() } else { vec![] };
                    let s = crate::misc::set_from(th, &keys)?;
                    root(s);
                    self.objs[idx] = s;
                    return self.post(th, s);
                }
                let o = call_str(th, k, "allocate", &[])?;
                self.reg(o);
                let cnt = self.long(th)?;
                for _ in 0..cnt {
                    let key = self.symbol(th)?;
                    let val = self.load(th)?;
                    if is_exception(o) && sym_str(key) == "mesg" {
                        ivar_set_raw(o, sym::IV_MESG, val);
                    } else if is_exception(o) && sym_str(key) == "bt" {
                        ivar_set_raw(o, sym::IV_BT, val);
                    } else {
                        ivar_set_raw(o, key, val);
                    }
                }
                self.post(th, o)
            }
            b'S' => {
                let n = self.symbol(th)?;
                let k = self.path(th, sym_bytes(n))?;
                let idx = self.reg(Value::NIL);
                let cnt = self.long(th)?;
                let h = hash_new();
                let vals = ary_new(vec![]);
                for _ in 0..cnt {
                    let m = self.symbol(th)?;
                    let x = self.load(th)?;
                    hash_set(th, h, m, x)?;
                    ary_push(vals, x);
                }
                let o = if is_a(k, crate::struct_::data_class()) || cdata(k).superclass == crate::struct_::data_class() || ancestors(k).contains(&crate::struct_::data_class()) {
                    call_kw(th, k, sym::NEW, &[h], Value::NIL, true)?
                } else {
                    let o = call_str(th, k, "allocate", &[])?;
                    for (i, x) in ary_ref(vals).clone().into_iter().enumerate() {
                        call_str(th, o, "[]=", &[fix(i as i64), x])?;
                    }
                    o
                };
                root(o);
                self.objs[idx] = o;
                self.post(th, o)
            }
            b'U' => {
                let n = self.symbol(th)?;
                let k = self.path(th, sym_bytes(n))?;
                // CRuby r_object TYPE_USRMARSHAL: the object is allocated and registered
                // before its data is read, so back-references inside the marshal_dump data
                // (ActiveRecord Association -> @proxy -> @association) resolve to it
                let pre = if k == vm().c.rational || k == vm().c.complex { None } else { Some(call_str(th, k, "allocate", &[])?) };
                if let Some(o) = pre {
                    root(o);
                }
                let idx = self.reg(pre.unwrap_or(Value::NIL));
                let data = self.load(th)?;
                let o = if let Some(o) = pre {
                    call_str(th, o, "marshal_load", &[data])?;
                    o
                } else if k == vm().c.rational {
                    let a = ary_ref(data).clone();
                    let kern = vm().c.kernel;
                    call_str(th, kern, "Rational", &a)?
                } else if k == vm().c.complex {
                    let a = ary_ref(data).clone();
                    let kern = vm().c.kernel;
                    call_str(th, kern, "Complex", &a)?
                } else {
                    let o = call_str(th, k, "allocate", &[])?;
                    call_str(th, o, "marshal_load", &[data])?;
                    o
                };
                root(o);
                self.objs[idx] = o;
                self.post(th, o)
            }
            b'u' => {
                let n = self.symbol(th)?;
                let k = self.path(th, sym_bytes(n))?;
                let b = self.bytes(th)?;
                let s = str_from_vec(b, ENC_BINARY);
                let o = call_str(th, k, "_load", &[s])?;
                self.reg(o);
                Ok(o)
            }
            b'e' => {
                let m = self.symbol(th)?;
                let md = self.path(th, sym_bytes(m))?;
                let o = self.load(th)?;
                // freeze: true froze the object already: CRuby extends before freezing
                let refreeze = self.freeze && o.is_heap() && hdr(o).flags & FL_FROZEN != 0;
                if refreeze {
                    jdruby_gc::fl_clear(o, FL_FROZEN);
                }
                let r = call_str(th, o, "extend", &[md]);
                if refreeze {
                    jdruby_gc::fl_set(o, FL_FROZEN);
                }
                r?;
                Ok(o)
            }
            _ => Err(th.arg_error(format!("dump format error(0x{:x})", c))),
        }
    }
}
fn m_dump(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 3)?;
    let mut io = Value::NIL;
    let mut depth = -1i64;
    for &x in &a[1..] {
        if is_integer(x) {
            depth = expect_int(th, x)?;
        } else {
            io = x;
        }
    }
    let mut d = Dumper { out: vec![4, 8], syms: vec![], objs: vec![], depth: if depth < 0 { i64::MAX } else { depth } }; // compat11: CRuby's limit (w_object)
    // compat11: the port must respond to #write (TypeError) and is switched to binmode
    if io.truthy() {
        if !respond_to(io, intern("write"), true) {
            return Err(th.type_error("instance of IO needed"));
        }
        if respond_to(io, intern("binmode"), true) {
            call_str(th, io, "binmode", &[])?;
        }
    }
    let g = root_scope();
    dump(th, &mut d, a[0])?;
    drop(g);
    let s = str_from_vec(d.out, ENC_BINARY);
    if io.truthy() {
        call_str(th, io, "write", &[s])?;
        return Ok(io);
    }
    Ok(s)
}
fn m_load(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let from_io = !is_string(a[0]) && respond_to(a[0], intern("read"), true);
    let (b, io) = if is_string(a[0]) {
        (rstr(a[0]).s.clone(), Value::NIL)
    } else if from_io {
        // marshal.c rb_marshal_load: a stream is switched to binmode first; its bytes are
        // read as needed (a String source that runs out is ArgumentError, a stream EOFError)
        if respond_to(a[0], intern("binmode"), true) {
            call_str(th, a[0], "binmode", &[])?;
        }
        (vec![], a[0])
    } else {
        (rstr(expect_str(th, a[0])?).s.clone(), Value::NIL)
    };
    let freeze = kw_get(th, kw, "freeze")?.is_some_and(|v| v.truthy());
    let _g = root_scope();
    root(io);
    let mut l = Loader { b, pos: 0, syms: vec![], objs: vec![], proc_: arg(&a, 1), freeze, io };
    l.need(th, 2)?;
    let (major, minor) = (l.b[0], l.b[1]);
    if major != 4 || minor > 8 {
        return Err(th.type_error(format!("incompatible marshal file format (can't be read)\n\tformat version 4.8 required; {}.{} given", major, minor)));
    }
    l.pos = 2;
    l.load(th)
}
pub fn init() {
    let m = vm().c.marshal;
    def_mf(m, "dump", -1, m_dump);
    def_mf(m, "load", -1, m_load);
    def_mf(m, "restore", -1, m_load);
    const_set(m, intern("MAJOR_VERSION"), fix(4));
    const_set(m, intern("MINOR_VERSION"), fix(8));
}
