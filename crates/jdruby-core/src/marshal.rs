//! Marshal format 4.8 (dump/load of core types, plain objects, Structs, user hooks).
use crate::util::*;
use jdruby_runtime::*;
use crate::regexp::is_regexp;
use num_bigint::{BigInt, Sign};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Dumper {
    out: Vec<u8>,
    // Value hashes the VM identity directly. No user #hash or #eql? runs.
    syms: HashMap<Value, usize>,
    objs: HashMap<Value, usize>,
    encodings: HashMap<u64, usize>,
    userdefs: HashSet<Value>,
    next_object: usize,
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
        if let Some(&i) = self.syms.get(&s) {
            self.byte(b';');
            self.long(i as i64);
            return;
        }
        self.syms.insert(root(s), self.syms.len());
        let b = sym_bytes(s);
        let enc = symbol_encoding(s);
        // UTF-16/32 can have only low bytes without being ASCII-compatible.
        let carry_enc = enc != ENC_BINARY && !(b.is_ascii() && crate::string::enc_info(enc).ascii);
        if carry_enc {
            self.byte(b'I');
        }
        self.byte(b':');
        self.bytes(b);
        if carry_enc {
            self.long(1);
            self.encoding(enc);
        }
    }
    fn encoding(&mut self, enc: u64) {
        match enc {
            ENC_UTF8 | ENC_ASCII => {
                self.symbol(intern("E"));
                self.byte(if enc == ENC_UTF8 { b'T' } else { b'F' });
            }
            ENC_BINARY => {}
            _ => {
                // marshal.c encoding_name shares the name String between
                // all objects in this stream, including regexps and symbols.
                self.symbol(intern("encoding"));
                if let Some(&i) = self.encodings.get(&enc) {
                    self.byte(b'@');
                    self.long(i as i64);
                } else {
                    self.encodings.insert(enc, self.next_object);
                    self.next_object += 1;
                    self.byte(b'"');
                    self.bytes(crate::string::enc_info(enc).name.as_bytes());
                }
            }
        }
    }
    fn link(&mut self, v: Value) -> bool {
        if let Some(&i) = self.objs.get(&v) {
            self.byte(b'@');
            self.long(i as i64);
            return true;
        }
        false
    }
    fn remember(&mut self, v: Value) {
        // A hook can return a temporary object or mutate the rest of the
        // graph. The object table remains live through the complete dump.
        // w_bigfixnum advances the index but never writes links for fixnums.
        if !v.is_fixnum() {
            self.objs.insert(root(v), self.next_object);
        }
        self.next_object += 1;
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
/// (nearest first) before its type byte. A singleton class with its own
/// methods or instance variables cannot be dumped.
fn extended(th: &mut Thread, d: &mut Dumper, v: Value) -> R<()> {
    if !v.is_heap() || is_class_or_module(v) {
        return Ok(());
    }
    let sc = class_of(v);
    if !sc.is_heap() || !cdata(sc).singleton {
        return Ok(());
    }
    // Like marshal.c w_extended, inspect the actual singleton class.
    // Private methods count too. The object may override reflection APIs.
    if !cdata(sc).mtable.is_empty() || !user_ivars(sc).is_empty() {
        return Err(th.type_error("singleton can't be dumped"));
    }
    let base = obj_class(v);
    let n = ancestors(sc).len().saturating_sub(ancestors(base).len());
    let mods = ancestors(sc)[..n].to_vec();
    root_all(&mods);
    for (i, mut m) in mods.into_iter().enumerate() {
        if m == sc {
            if i == 0 {
                continue;
            }
            // The class name separates prepended and extended modules.
            m = base;
        }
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
    check_native_stack(th)?;
    if d.depth == 0 {
        return Err(th.arg_error("exceed depth limit"));
    }
    let parent_limit = d.depth;
    if d.depth > 0 {
        d.depth -= 1;
    }
    let r = dump_inner(th, d, v);
    d.depth = parent_limit;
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
    if d.link(v) {
        return Ok(());
    }
    if is_integer(v) {
        d.remember(v);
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
        d.remember(v);
        d.byte(b'f');
        let s = float_repr(float_val(v));
        d.bytes(s.as_bytes());
        return Ok(());
    }
    let cls = obj_class(v);
    // user hooks
    if !is_class_or_module(v) && respond_to(v, intern("marshal_dump"), true) {
        d.remember(v);
        let data = call_str(th, v, "marshal_dump", &[])?;
        // A user-defined dump carries the payload, not the singleton class.
        // Explicit 'e' records in an input stream can still override the loader.
        d.byte(b'U');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        return dump(th, d, data);
    }
    if !is_class_or_module(v) && respond_to(v, intern("_dump"), true) {
        if !d.userdefs.insert(root(v)) {
            return Err(th.runtime_error("can't dump recursive object using _dump()"));
        }
        let s = call_str(th, v, "_dump", &[int_from_i64(d.depth)])?;
        if !is_string(s) {
            return Err(th.type_error("_dump() must return string"));
        }
        // Time#_dump also carries private attributes without an @ prefix.
        let mut sivs = ivar_list(s);
        for k in ["nano_num", "nano_den", "submicro", "offset", "zone"] {
            if ivar_defined(s, intern(k)) {
                sivs.push((intern(k), ivar_get(s, intern(k))));
            }
        }
        let enc = str_enc(s);
        let n = usize::from(enc != ENC_BINARY) + sivs.len();
        root_pairs(&sivs);
        if n > 0 {
            d.byte(b'I');
        }
        d.byte(b'u');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        d.bytes(&rstr(s).s);
        if n > 0 {
            d.long(n as i64);
            d.encoding(enc);
            for (k, x) in sivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
        }
        // _load receives a String with all its attributes. Only the return
        // value becomes linkable, after those attributes have been loaded.
        d.userdefs.remove(&v);
        d.remember(v);
        return Ok(());
    }
    d.remember(v);
    // Hooks can mutate the original graph while we descend. Keep every
    // snapshot used after a recursive call visible to the collector.
    let ivs = if is_kind(v, Kind::Object) { vec![] } else { user_ivars(v) };
    root_pairs(&ivs);
    let uclass = |th: &mut Thread, d: &mut Dumper, base: Value| -> R<()> {
        extended(th, d, v)?;
        if cls != base {
            d.byte(b'C');
            let cp = class_path(th, cls)?;
            d.symbol(cp);
        }
        Ok(())
    };
    if is_string(v) {
        let enc = str_enc(v);
        let n = usize::from(enc != ENC_BINARY) + ivs.len();
        if n > 0 {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.string)?;
        d.byte(b'"');
        d.bytes(&rstr(v).s);
        if n > 0 {
            d.long(n as i64);
            d.encoding(enc);
            for (k, x) in ivs {
                d.symbol(k);
                dump(th, d, x)?;
            }
        }
        return Ok(());
    }
    if is_regexp(v) {
        let re = typed::<crate::regexp::Re>(v).ok_or_else(|| th.type_error("uninitialized Regexp"))?;
        let src = crate::regexp::source_bytes(th, re)?;
        let opts = crate::regexp::public_options(re);
        // marshal.c w_encoding with the Regexp's own encoding: binary -> none,
        // UTF-8 -> E true, US-ASCII -> E false, others -> encoding "<name>"
        let enc = re.enc;
        let n = usize::from(enc != ENC_BINARY) + ivs.len();
        if n > 0 {
            d.byte(b'I');
        }
        uclass(th, d, vm().c.regexp)?;
        d.byte(b'/');
        d.bytes(&src);
        d.byte((opts & 0xff) as u8);
        if n > 0 {
            d.long(n as i64);
            d.encoding(enc);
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
        root_all(&items);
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
        root_pairs(&pairs);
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
        if !ivs.is_empty() {
            d.byte(b'I');
        }
        extended(th, d, v)?;
        d.byte(b'S');
        let cp = class_path(th, cls)?;
        d.symbol(cp);
        let ms = crate::struct_::members_of(cls);
        let data = typed::<crate::struct_::StructData>(v).ok_or_else(|| th.type_error(format!("class {} not a struct", class_name(cls))))?;
        let vals = data.vals().to_vec();
        if ms.len() != vals.len() {
            return Err(th.type_error("struct size differs"));
        }
        root_all(&vals);
        d.long(ms.len() as i64);
        for (m, x) in ms.into_iter().zip(vals) {
            d.symbol(m);
            dump(th, d, x)?;
        }
        dump_ivars(th, d, ivs)?;
        return Ok(());
    }
    if let Some(status) = typed::<crate::process::PStatus>(v) {
        let (pid, code) = (status.pid, status.st);
        d.byte(b'o');
        d.symbol(class_path(th, cls)?);
        d.long(if pid == 0 { 0 } else { 2 });
        if pid != 0 {
            d.symbol(intern("status"));
            dump(th, d, fix(code as i64))?;
            d.symbol(intern("pid"));
            dump(th, d, fix(pid as i64))?;
        }
        return Ok(());
    }
    if is_kind(v, Kind::Object) || is_exception(v) {
        if is_a(v, vm().c.set) {
            // set.c compat_dumper writes a separate Hash whose default is
            // false. Its identity flag, depth and links follow Hash rules.
            extended(th, d, v)?;
            let h = ivar_get(v, intern("__h"));
            let payload = root(hash_new());
            if is_hash(h) {
                hash_copy_into(payload, h);
            }
            hash_set_default(payload, Value::FALSE);
            d.byte(b'o');
            d.symbol(class_path(th, cls)?);
            d.long(1);
            d.symbol(intern("@hash"));
            return dump(th, d, payload);
        }
        // Thread::Mutex / Queue / ConditionVariable are C data in CRuby: not dumpable
        for n in ["Mutex", "Queue", "ConditionVariable"] {
            if let Some(k) = const_get_own(vm().c.thread, intern(n)) {
                if is_class(k) && is_a(v, k) {
                    // thread_sync.c: Queue/SizedQueue/ConditionVariable define marshal_dump
                    // raising "can't dump"; Mutex has no dumper at all
                    let msg = if n == "Mutex" { format!("no _dump_data is defined for class {}", class_name(cls)) } else { format!("can't dump {}", class_name(cls)) };
                    return Err(th.type_error(msg));
                }
            }
        }
        extended(th, d, v)?;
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
            let cause = ivar_get(v, sym::IV_CAUSE);
            if !cause.is_nil() {
                ivs.push((sym::IV_CAUSE, cause));
            }
        }
        root_pairs(&ivs);
        d.long(ivs.len() as i64);
        for (k, x) in ivs {
            d.symbol(k);
            dump(th, d, x)?;
        }
        return Ok(());
    }
    if v.is_heap() && is_typed_kind(kind_of_heap(v)) && respond_to(v, intern("_dump_data"), true) {
        extended(th, d, v)?;
        d.byte(b'd');
        d.symbol(class_path(th, cls)?);
        let data = call_str(th, v, "_dump_data", &[])?;
        return dump(th, d, data);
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

fn marshal_encoding(th: &mut Thread, key: &[u8], value: Value) -> R<Option<u64>> {
    match key {
        b"E" if value == Value::TRUE => Ok(Some(ENC_UTF8)),
        b"E" if value == Value::FALSE => Ok(Some(ENC_ASCII)),
        b"encoding" => {
            let name = expect_str(th, value)?;
            Ok(crate::string::enc_index_by_name(&str_lossy(name)))
        }
        _ => Ok(None),
    }
}

struct Loader {
    b: Vec<u8>,
    pos: usize,
    syms: Vec<Value>,
    objs: Vec<Value>,
    complete: Vec<bool>,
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
        let end = self.pos.checked_add(n).ok_or_else(|| th.arg_error("marshaled data too big"))?;
        while self.b.len() < end {
            if self.io.is_nil() {
                return Err(th.arg_error("marshal data too short"));
            }
            let want = end - self.b.len();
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
        let n = self.length(th)?;
        self.need(th, n)?;
        let v = self.b[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(v)
    }
    fn length(&mut self, th: &mut Thread) -> R<usize> {
        usize::try_from(self.long(th)?).map_err(|_| th.arg_error("negative length"))
    }
    fn symbol(&mut self, th: &mut Thread) -> R<Value> {
        check_native_stack(th)?;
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
                let mut c2 = self.byte(th)?;
                while c2 == b'I' {
                    c2 = self.byte(th)?;
                }
                if c2 == b';' {
                    return Err(th.arg_error("dump format error (symlink with encoding)"));
                }
                let s = self.symbol_body(th, c2)?;
                let idx = self.syms.len().saturating_sub(1);
                let n = self.length(th)?;
                let mut enc = None;
                for _ in 0..n {
                    let k = self.symbol(th)?;
                    let x = self.load(th)?;
                    if let Some(e) = marshal_encoding(th, sym_bytes(k), x)? {
                        enc = Some(e);
                    }
                }
                match enc {
                    Some(e) if c2 == b':' => {
                        let s2 = if crate::string::enc_info(e).ascii { intern_bytes_enc(sym_bytes(s), e) } else { intern_encoded_symbol(sym_bytes(s), e) };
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
        self.complete.push(false);
        self.objs.len() - 1
    }
    fn post(&mut self, th: &mut Thread, v: Value) -> R {
        // CRuby r_leave: freeze: true dedups plain Strings (rb_str_to_interned_str)
        let v = if self.freeze && is_string(v) && class_of(v) == vm().c.string && ivar_list(v).is_empty() {
            call_str(th, v, "-@", &[])?
        } else if self.freeze && !is_class_or_module(v) {
            freeze(v)
        } else {
            v
        };
        if self.proc_.truthy() {
            // A replacement returned by the load proc is absent from the
            // object table and can outlive another callback (e.g. Hash key).
            return call_proc(th, self.proc_, &[v], Value::NIL).map(root);
        }
        Ok(v)
    }
    fn load(&mut self, th: &mut Thread) -> R {
        check_native_stack(th)?;
        let c = self.byte(th)?;
        self.load_body(th, c)
    }
    /// Read the encoding attributes of a String (including the source of
    /// a Regexp or an _load payload) without dispatching through overrides.
    fn set_ivars(&mut self, th: &mut Thread, v: Value, payload: bool) -> R<()> {
        let n = self.length(th)?;
        for _ in 0..n {
            let k = self.symbol(th)?;
            let x = self.load(th)?;
            let kb = sym_bytes(k);
            if is_string(v) {
                if let Some(enc) = marshal_encoding(th, kb, x)? {
                    crate::string::force_enc(v, enc);
                    continue;
                }
            }
            if payload || kb.first() == Some(&b'@') {
                if !v.is_heap() {
                    return Err(th.arg_error("dump format error"));
                }
                ivar_set_raw(v, k, x);
            }
        }
        Ok(())
    }
    fn path(&mut self, th: &mut Thread, name: &[u8]) -> R {
        let s = str_from(String::from_utf8_lossy(name).into_owned());
        let obj = vm().c.object;
        match call_str(th, obj, "const_get", &[s]) {
            Ok(c) if is_class_or_module(c) => Ok(root(c)),
            Ok(_) => Err(th.arg_error(format!("{} does not refer to class/module", String::from_utf8_lossy(name)))),
            Err(_) => {
                th.clear_pending();
                Err(th.arg_error(format!("undefined class/module {}", String::from_utf8_lossy(name))))
            }
        }
    }
    fn class_path(&mut self, th: &mut Thread, name: &[u8]) -> R {
        let class = self.path(th, name)?;
        if !is_class(class) {
            return Err(th.arg_error(format!("{} does not refer to class", String::from_utf8_lossy(name))));
        }
        if cdata(class).singleton {
            return Err(th.type_error("singleton can't be loaded"));
        }
        Ok(class)
    }
    fn load_body(&mut self, th: &mut Thread, mut c: u8) -> R {
        // Consume only the wrappers of this object. Nested objects are loaded
        // independently, so an outer extension never leaks into a payload.
        let mut modules = Vec::new();
        let mut prepended = None;
        let mut ivars = false;
        loop {
            match c {
                b'I' if !ivars => ivars = true,
                b'e' => {
                    let name = self.symbol(th)?;
                    let m = self.path(th, sym_bytes(name))?;
                    if is_class(m) {
                        if prepended.is_some() || cdata(m).singleton {
                            return Err(th.arg_error("dump format error (prepended class)"));
                        }
                        // A class ends the group of prepends. Later 'e'
                        // wrappers belong to the object below this group.
                        prepended = Some((m, std::mem::take(&mut modules)));
                    } else if is_module(m) {
                        modules.push(m);
                    } else {
                        return Err(th.arg_error("dump format error (extension)"));
                    }
                }
                _ => break,
            }
            c = self.byte(th)?;
        }
        let idx = self.objs.len();
        let v = match c {
            b'0' => Value::NIL,
            b'T' => Value::TRUE,
            b'F' => Value::FALSE,
            b'i' => fix(self.long(th)?),
            b':' if ivars => {
                self.pos -= 1;
                ivars = false;
                self.symbol_body(th, b'I')?
            }
            b':' => self.symbol_body(th, c)?,
            b';' => return self.symbol_body(th, c),
            b'@' => {
                let i = self.long(th)? as usize;
                let linked = self.objs.get(i).copied().ok_or_else(|| th.arg_error("dump format error (unlinked)"))?;
                // A cycle may reference an object before it has all its
                // members. Do not expose a partial object to the load proc.
                return if self.complete[i] { self.post(th, linked) } else { Ok(linked) };
            }
            b'u' => {
                // CRuby r_object: the ivars of an _dump String are set on it before
                // _load (Time keeps nano_num/nano_den/offset there, no @)
                let n = self.symbol(th)?;
                let k = self.class_path(th, sym_bytes(n))?;
                if !respond_to(k, intern("_load"), true) {
                    return Err(th.type_error(format!("class {} needs to have method '_load'", class_name(k))));
                }
                let b = self.bytes(th)?;
                let s = str_from_vec(b, ENC_BINARY);
                root(s);
                if ivars {
                    self.set_ivars(th, s, true)?;
                    ivars = false;
                }
                let o = call_str(th, k, "_load", &[s])?;
                // TYPE_USERDEF registers the result of _load before calling
                // the compatibility loader. Links to an Encoding refer to
                // the name String, while the first value is the Encoding.
                self.reg(o);
                if k == vm().c.encoding { call_str(th, k, "find", &[o])? } else { o }
            }
            _ => self.load_body_raw(th, c, None, false, &mut modules, &mut ivars)?,
        };
        if !v.is_heap() && (!modules.is_empty() || prepended.is_some()) {
            return Err(th.type_error("can't define singleton"));
        }
        while let Some(m) = modules.pop() {
            extend_object(th, v, m)?;
        }
        if let Some((k, mut front)) = prepended {
            if class_of(v) != k {
                return Err(th.arg_error(format!(
                    "prepended class {} differs from class {}", class_name(k), class_name(obj_class(v))
                )));
            }
            let sc = singleton_class(th, v)?;
            while let Some(m) = front.pop() {
                prepend_module(th, sc, m)?;
            }
        }
        if ivars {
            self.set_ivars(th, v, false)?;
        }
        // TYPE_USERDEF and TYPE_USRMARSHAL use a separate completion
        // path in CRuby. Their links are returned directly.
        if !matches!(c, b'u' | b'U') && self.objs.get(idx) == Some(&v) {
            self.complete[idx] = true;
        }
        self.post(th, v)
    }
    fn load_body_raw(&mut self, th: &mut Thread, c: u8, ucls: Option<Value>, by_id: bool, modules: &mut Vec<Value>, ivars: &mut bool) -> R {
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
                let n = self.length(th)?.checked_mul(2).ok_or_else(|| th.arg_error("marshaled data too big"))?;
                self.need(th, n)?;
                let x = BigInt::from_bytes_le(if sign == b'-' { Sign::Minus } else { Sign::Plus }, &self.b[self.pos..self.pos + n]);
                self.pos += n;
                let v = int_from_big(x);
                self.reg(v);
                Ok(v)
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
                Ok(v)
            }
            b'[' => {
                let n = self.length(th)?;
                let a = ary_new(vec![]);
                if let Some(k) = ucls {
                    hdr(a).class = k;
                }
                self.reg(a);
                for _ in 0..n {
                    let x = self.load(th)?;
                    ary_push(a, x);
                }
                Ok(a)
            }
            b'{' | b'}' => {
                let n = self.length(th)?;
                let h = hash_new();
                // Equal but distinct keys must survive insertion. Switching
                // on identity after insertion cannot recover collapsed keys.
                rhash(h).h.cmp_id = by_id;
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
                Ok(h)
            }
            b'/' => {
                // The pattern's character set is stored after its bytes.
                // Build it only after reading those attributes, as marshal.c
                // does, so wide or multibyte input is interpreted correctly.
                let src = root(str_from_vec(self.bytes(th)?, ENC_BINARY));
                let opts = self.byte(th)? as i64;
                let idx = self.reg(Value::NIL);
                if *ivars {
                    self.set_ivars(th, src, false)?;
                    *ivars = false;
                }
                let r = root(crate::regexp::r_new_plain(th, &[src, fix(opts)])?);
                if let Some(k) = ucls {
                    hdr(r).class = k;
                }
                for (name, value) in user_ivars(src) {
                    ivar_set_raw(r, name, value);
                }
                self.objs[idx] = r;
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
                Ok(k)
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
                let expected = match c2 {
                    b'{' | b'}' => vm().c.hash,
                    b'[' => vm().c.array,
                    b'"' => vm().c.string,
                    b'/' => vm().c.regexp,
                    _ => return Err(th.arg_error("dump format error (user class)")),
                };
                if !is_class(k) || !ancestors(k).contains(&expected) {
                    return Err(th.arg_error("dump format error (user class)"));
                }
                self.load_body_raw(th, c2, Some(k), by_id, modules, ivars)
            }
            b'o' => {
                let n = self.symbol(th)?;
                let nb = sym_bytes(n).to_vec();
                if nb == b"Range" {
                    let idx = self.reg(Value::NIL);
                    let cnt = self.length(th)?;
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
                    return Ok(r);
                }
                let k = self.class_path(th, &nb)?;
                if Some(k) == const_get_own(vm().c.process, intern("Status")) {
                    let status = alloc_instance(th, k)?;
                    self.reg(status);
                    let mut pid = Value::NIL;
                    let mut code = Value::NIL;
                    let cnt = self.length(th)?;
                    for _ in 0..cnt {
                        let key = self.symbol(th)?;
                        let val = self.load(th)?;
                        match sym_str(key) {
                            "pid" => pid = val,
                            "status" => code = val,
                            _ => {}
                        }
                    }
                    let pid = if pid.is_nil() { 0 } else { crate::io::io_int(th, pid)? };
                    let code = if code.is_nil() { 0 } else { crate::io::io_int(th, code)? };
                    let st = typed::<crate::process::PStatus>(status).ok_or_else(|| th.arg_error("dump format error"))?;
                    st.pid = pid;
                    st.st = code;
                    return Ok(status);
                }
                if class_includes(k, vm().c.set) {
                    let set = alloc_instance(th, k)?;
                    if !is_kind(set, Kind::Object) {
                        return Err(th.arg_error("dump format error"));
                    }
                    self.reg(set);
                    let cnt = self.length(th)?;
                    let mut h = Value::NIL;
                    for _ in 0..cnt {
                        let name = self.symbol(th)?;
                        let value = self.load(th)?;
                        if name == intern("@hash") {
                            h = value;
                        }
                    }
                    if !is_hash(h) {
                        return Err(th.type_error(format!("wrong argument type {} (expected Hash)", class_name(obj_class(h)))));
                    }
                    // compat_loader consumes the entries into a separate
                    // table. The load proc may keep its own copy of @hash.
                    let entries = hash_pairs(h);
                    root_pairs(&entries);
                    let table = root(hash_new());
                    rhash(table).h.cmp_id = rhash(h).h.cmp_id;
                    ivar_set_raw(set, intern("__h"), table);
                    for (key, val) in entries {
                        if val != Value::TRUE {
                            return Err(th.runtime_error(format!("expect true as Set value: {}", class_name(obj_class(val)))));
                        }
                        hash_set(th, table, key, Value::TRUE)?;
                    }
                    return Ok(set);
                }
                let o = alloc_instance(th, k)?;
                if !is_kind(o, Kind::Object) && !is_exception(o) {
                    return Err(th.arg_error("dump format error"));
                }
                self.reg(o);
                let cnt = self.length(th)?;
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
                Ok(o)
            }
            b'S' => {
                let n = self.symbol(th)?;
                let k = self.class_path(th, sym_bytes(n))?;
                let cnt = self.length(th)?;
                let o = alloc_instance(th, k)?;
                let fields = typed::<crate::struct_::StructData>(o).ok_or_else(|| th.type_error(format!("class {} not a struct", class_name(k))))?;
                let members = crate::struct_::members_of(k);
                if cnt != members.len() || cnt != fields.vals().len() {
                    return Err(th.type_error(format!("struct {} not compatible (struct size differs)", class_name(k))));
                }
                // Register before reading values so a field may refer back
                // to its own record. Marshal bypasses constructors and []=.
                self.reg(o);
                for (i, member) in members.into_iter().enumerate() {
                    let slot = self.symbol(th)?;
                    if member != slot {
                        return Err(th.type_error(format!("struct {} not compatible (:{} for :{})", class_name(k), sym_str(slot), sym_str(member))));
                    }
                    let x = self.load(th)?;
                    typed::<crate::struct_::StructData>(o).ok_or_else(|| th.arg_error("dump format error"))?.set(i, x);
                    wb(o, x);
                }
                if class_includes(k, crate::struct_::data_class()) {
                    freeze(o);
                }
                Ok(o)
            }
            b'U' => {
                let n = self.symbol(th)?;
                let k = self.class_path(th, sym_bytes(n))?;
                // CRuby r_object TYPE_USRMARSHAL: the object is allocated and registered
                // before its data is read, so back-references inside the marshal_dump data
                // (ActiveRecord Association -> @proxy -> @association) resolve to it
                let pre = if k == vm().c.rational || k == vm().c.complex { None } else { Some(alloc_instance(th, k)?) };
                if let Some(o) = pre {
                    root(o);
                    while let Some(m) = modules.pop() {
                        extend_object(th, o, m)?;
                    }
                    if !respond_to(o, intern("marshal_load"), true) {
                        return Err(th.type_error(format!("instance of {} needs to have method 'marshal_load'", class_name(k))));
                    }
                }
                let idx = self.reg(pre.unwrap_or(Value::NIL));
                let data = self.load(th)?;
                let o = if let Some(o) = pre {
                    call_str(th, o, "marshal_load", &[data])?;
                    if data.is_heap() {
                        for (name, value) in user_ivars(data) {
                            if !ivar_defined(o, name) {
                                ivar_set_raw(o, name, value);
                            }
                        }
                    }
                    o
                } else if !is_array(data) {
                    return Err(th.arg_error("wrong dump data"));
                } else if k == vm().c.rational {
                    let a = ary_ref(data).clone();
                    let kern = vm().c.kernel;
                    call_str(th, kern, "Rational", &a)?
                } else if k == vm().c.complex {
                    let a = ary_ref(data).clone();
                    let kern = vm().c.kernel;
                    call_str(th, kern, "Complex", &a)?
                } else {
                    return Err(th.arg_error("dump format error"));
                };
                root(o);
                self.objs[idx] = o;
                Ok(o)
            }
            b'd' => {
                let n = self.symbol(th)?;
                let k = self.class_path(th, sym_bytes(n))?;
                let o = alloc_instance(th, k)?;
                if !o.is_heap() || !is_typed_kind(kind_of_heap(o)) {
                    return Err(th.arg_error("dump format error"));
                }
                self.reg(o);
                if !respond_to(o, intern("_load_data"), true) {
                    return Err(th.type_error(format!("class {} needs to have instance method '_load_data'", class_name(k))));
                }
                let data = self.load(th)?;
                call_str(th, o, "_load_data", &[data])?;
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
    let mut d = Dumper { out: vec![4, 8], depth, ..Dumper::default() };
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
    let mut l = Loader { b, pos: 0, syms: vec![], objs: vec![], complete: vec![], proc_: arg(&a, 1), freeze, io };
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
