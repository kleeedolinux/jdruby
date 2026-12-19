//! "digest.so" and "digest/{md5,sha1,sha2,rmd160,bubblebabble}.so": the C part of
//! CRuby's ext/digest (Digest::Instance, Digest::Class, Digest::Base and the
//! algorithm classes) on the RustCrypto hashers. The reference's digest.rb,
//! digest/loader.rb and digest/sha2.rb are loaded unmodified on top.
use crate::util::*;
use jdruby_runtime::*;
use md5::Digest as _;

#[derive(Clone)]
pub(crate) enum H {
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha384(sha2::Sha384),
    Sha512(sha2::Sha512),
    Rmd160(ripemd::Ripemd160),
    Sha224(sha2::Sha224),
    Sha512_256(sha2::Sha512_256),
    Sha512_224(sha2::Sha512_224),
    Sha3_224(sha3::Sha3_224),
    Sha3_256(sha3::Sha3_256),
    Sha3_384(sha3::Sha3_384),
    Sha3_512(sha3::Sha3_512),
}
impl H {
    pub(crate) fn new(algo: &str) -> Option<H> {
        Some(match algo {
            "MD5" => H::Md5(md5::Md5::new()),
            "SHA1" => H::Sha1(sha1::Sha1::new()),
            "SHA256" => H::Sha256(sha2::Sha256::new()),
            "SHA384" => H::Sha384(sha2::Sha384::new()),
            "SHA512" => H::Sha512(sha2::Sha512::new()),
            "RMD160" => H::Rmd160(ripemd::Ripemd160::new()),
            "SHA224" => H::Sha224(sha2::Sha224::new()),
            "SHA512-256" => H::Sha512_256(sha2::Sha512_256::new()),
            "SHA512-224" => H::Sha512_224(sha2::Sha512_224::new()),
            "SHA3-224" => H::Sha3_224(sha3::Sha3_224::new()),
            "SHA3-256" => H::Sha3_256(sha3::Sha3_256::new()),
            "SHA3-384" => H::Sha3_384(sha3::Sha3_384::new()),
            "SHA3-512" => H::Sha3_512(sha3::Sha3_512::new()),
            _ => return None,
        })
    }
    pub(crate) fn update(&mut self, b: &[u8]) {
        match self {
            H::Md5(h) => h.update(b),
            H::Sha1(h) => h.update(b),
            H::Sha256(h) => h.update(b),
            H::Sha384(h) => h.update(b),
            H::Sha512(h) => h.update(b),
            H::Rmd160(h) => h.update(b),
            H::Sha224(h) => h.update(b),
            H::Sha512_256(h) => h.update(b),
            H::Sha512_224(h) => h.update(b),
            H::Sha3_224(h) => h.update(b),
            H::Sha3_256(h) => h.update(b),
            H::Sha3_384(h) => h.update(b),
            H::Sha3_512(h) => h.update(b),
        }
    }
    pub(crate) fn finish(&self) -> Vec<u8> {
        match self.clone() {
            H::Md5(h) => h.finalize().to_vec(),
            H::Sha1(h) => h.finalize().to_vec(),
            H::Sha256(h) => h.finalize().to_vec(),
            H::Sha384(h) => h.finalize().to_vec(),
            H::Sha512(h) => h.finalize().to_vec(),
            H::Rmd160(h) => h.finalize().to_vec(),
            H::Sha224(h) => h.finalize().to_vec(),
            H::Sha512_256(h) => h.finalize().to_vec(),
            H::Sha512_224(h) => h.finalize().to_vec(),
            H::Sha3_224(h) => h.finalize().to_vec(),
            H::Sha3_256(h) => h.finalize().to_vec(),
            H::Sha3_384(h) => h.finalize().to_vec(),
            H::Sha3_512(h) => h.finalize().to_vec(),
        }
    }
    pub(crate) fn block_len(&self) -> usize {
        match self {
            H::Md5(_) | H::Sha1(_) | H::Sha256(_) | H::Rmd160(_) | H::Sha224(_) => 64,
            H::Sha3_224(_) => 144,
            H::Sha3_256(_) => 136,
            H::Sha3_384(_) => 104,
            H::Sha3_512(_) => 72,
            H::Sha384(_) | H::Sha512(_) | H::Sha512_256(_) | H::Sha512_224(_) => 128,
        }
    }
    pub(crate) fn digest_len(&self) -> usize {
        match self {
            H::Md5(_) => 16,
            H::Sha1(_) | H::Rmd160(_) => 20,
            H::Sha224(_) | H::Sha512_224(_) | H::Sha3_224(_) => 28,
            H::Sha512_256(_) | H::Sha3_256(_) => 32,
            H::Sha3_384(_) => 48,
            H::Sha3_512(_) => 64,
            H::Sha256(_) => 32,
            H::Sha384(_) => 48,
            H::Sha512(_) => 64,
        }
    }
}
struct Base {
    algo: String,
    h: H,
}
impl Payload for Base {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Base { algo: self.algo.clone(), h: self.h.clone() }))
    }
}

fn hexencode(b: &[u8]) -> Value {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{:02x}", x));
    }
    str_from(s)
}
fn bytes_arg(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = expect_str(th, v)?;
    Ok(str_bytes(s).to_vec())
}
fn unimpl(th: &mut Thread, s: Value, m: &str) -> Exc {
    let n = class_name(obj_class(s));
    th.raise(vm().c.runtime_error, &format!("{} does not implement {}()", n, m))
}
fn base(th: &mut Thread, s: Value) -> R<&'static mut Base> {
    typed::<Base>(s).ok_or_else(|| th.raise(vm().c.not_implemented_error, "Digest::Base is an abstract class"))
}
fn base_alloc(th: &mut Thread, c: Value) -> R {
    // the algorithm comes from the nearest class with metadata
    let mut k = c;
    loop {
        if k.is_nil() {
            break;
        }
        let m = ivar_get(k, intern("__digest_algo"));
        if is_string(m) {
            let algo = str_lossy(m);
            let h = H::new(&algo).ok_or_else(|| th.raise(vm().c.not_implemented_error, "unknown digest algorithm"))?;
            return Ok(typed_new(c, Kind::Struct, Box::new(Base { algo, h })));
        }
        k = superclass_of(k);
    }
    Err(th.raise(vm().c.not_implemented_error, "Digest::Base is an abstract class"))
}

fn i_digest(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    if let Some(&str) = a.first() {
        call(th, s, intern("reset"), &[])?;
        call(th, s, intern("update"), &[str])?;
        let v = call(th, s, intern("finish"), &[])?;
        call(th, s, intern("reset"), &[])?;
        return Ok(v);
    }
    let c = call(th, s, intern("clone"), &[])?;
    call(th, c, intern("finish"), &[])
}
fn i_digest_bang(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let v = call(th, s, intern("finish"), &[])?;
    call(th, s, intern("reset"), &[])?;
    Ok(v)
}
fn hex_of(th: &mut Thread, v: Value) -> R {
    let b = bytes_arg(th, v)?;
    Ok(hexencode(&b))
}

fn digest_module(th: &mut Thread) -> R {
    let d = define_module("Digest");
    if !is_module(d) {
        return Err(th.type_error("Digest is not a module"));
    }
    Ok(d)
}

fn define_digest(th: &mut Thread) -> R<()> {
    let d = digest_module(th)?;
    def_s(d, "hexencode", 1, |th, _, a, _| hex_of(th, a[0]));
    let inst = define_module_under(d, "Instance");
    if !is_module(inst) {
        return Err(th.type_error("Digest::Instance is not a module"));
    }
    def(inst, "update", 1, |th, s, _, _| Err(unimpl(th, s, "update")));
    def_alias(inst, "<<", "update");
    def_private(inst, "finish", 0, |th, s, _, _| Err(unimpl(th, s, "finish")));
    def(inst, "reset", 0, |th, s, _, _| Err(unimpl(th, s, "reset")));
    def(inst, "new", 0, |th, s, _, _| { let c = call(th, s, intern("clone"), &[])?; call(th, c, intern("reset"), &[])?; Ok(c) });
    def(inst, "digest", -1, i_digest);
    def(inst, "digest!", 0, i_digest_bang);
    def(inst, "hexdigest", -1, |th, s, a, b| { let v = i_digest(th, s, a, b)?; hex_of(th, v) });
    def(inst, "hexdigest!", 0, |th, s, a, b| { let v = i_digest_bang(th, s, a, b)?; hex_of(th, v) });
    def(inst, "to_s", 0, |th, s, _, b| { let v = i_digest(th, s, &[], b)?; hex_of(th, v) });
    def(inst, "inspect", 0, |th, s, _, b| {
        let v = i_digest(th, s, &[], b)?;
        let h = bytes_arg(th, v)?;
        let hx = str_lossy(hexencode(&h));
        Ok(str_from(format!("#<{}: {}>", class_name(obj_class(s)), hx)))
    });
    def(inst, "==", 1, |th, s, a, b| {
        let o = a[0];
        let inst = const_get_own(vm().c.object, intern("Digest"))
            .filter(|&d| is_module(d))
            .and_then(|d| const_get_own(d, intern("Instance")));
        if inst.is_some_and(|m| is_module(m) && is_a(o, m)) {
            let x = i_digest(th, s, &[], b)?;
            let y = i_digest(th, o, &[], b)?;
            // #finish is overridable. Validate both results before treating
            // their native payloads as String buffers.
            let x = expect_str(th, x)?;
            let y = expect_str(th, y)?;
            return Ok(bool_v(x == y || str_bytes(x)[..] == str_bytes(y)[..]));
        }
        if !respond_to(o, intern("to_str"), false) && !is_string(o) {
            return Ok(Value::FALSE);
        }
        let other = bytes_arg(th, o)?;
        let x = i_digest(th, s, &[], b)?;
        let hx = str_lossy(hex_of(th, x)?);
        Ok(bool_v(hx.as_bytes() == &other[..]))
    });
    def(inst, "digest_length", 0, |th, s, _, b| {
        let v = i_digest(th, s, &[], b)?;
        Ok(usz(str_bytes(expect_str(th, v)?).len()))
    });
    def(inst, "size", 0, |th, s, _, _| call(th, s, intern("digest_length"), &[]));
    def(inst, "length", 0, |th, s, _, _| call(th, s, intern("digest_length"), &[]));
    def(inst, "block_length", 0, |th, s, _, _| Err(unimpl(th, s, "block_length")));

    let cls = define_class_under(d, "Class", vm().c.object);
    if !is_class(cls) {
        return Err(th.type_error("Digest::Class is not a class"));
    }
    include_module(th, cls, inst)?;
    def_private(cls, "initialize", 0, |_, _, _, _| Ok(Value::NIL));
    def_s(cls, "digest", -1, |th, c, a, _| {
        if a.is_empty() {
            return Err(th.arg_error("no data given"));
        }
        let o = call(th, c, sym::NEW, &a[1..])?;
        call(th, o, intern("digest"), &[a[0]])
    });
    def_s(cls, "hexdigest", -1, |th, c, a, _| {
        let v = call(th, c, intern("digest"), a)?;
        hex_of(th, v)
    });

    let b = define_class_under(d, "Base", cls);
    if !is_class(b) {
        return Err(th.type_error("Digest::Base is not a class"));
    }
    cdata(b).alloc = Some(base_alloc);
    def(b, "reset", 0, |th, s, _, _| { let x = base(th, s)?; x.h = H::new(&x.algo).unwrap(); Ok(s) });
    let upd: RFn = |th, s, a, _| { let bs = bytes_arg(th, a[0])?; base(th, s)?.h.update(&bs); Ok(s) };
    def(b, "update", 1, upd);
    def_alias(b, "<<", "update");
    def_private(b, "finish", 0, |th, s, _, _| { let x = base(th, s)?; let v = x.h.finish(); x.h = H::new(&x.algo).unwrap(); Ok(str_from_vec(v, ENC_BINARY)) });
    def(b, "digest_length", 0, |th, s, _, _| Ok(usz(base(th, s)?.h.digest_len())));
    def(b, "block_length", 0, |th, s, _, _| Ok(usz(base(th, s)?.h.block_len())));
    def(b, "initialize_copy", 1, |th, s, a, _| {
        if s == a[0] {
            return Ok(s);
        }
        let o = base(th, a[0])?;
        let (algo, h) = (o.algo.clone(), o.h.clone());
        let x = base(th, s)?;
        if x.algo != algo {
            return Err(th.type_error("different algorithms"));
        }
        x.h = h;
        Ok(s)
    });
    Ok(())
}

fn algo_class(th: &mut Thread, name: &str) -> R<()> {
    require(th, "digest")?;
    let d = digest_module(th)?;
    let b = const_get_own(d, intern("Base")).filter(|&c| is_class(c))
        .ok_or_else(|| th.type_error("Digest::Base is not a class"))?;
    let c = define_class_under(d, name, b);
    if !is_class(c) || !class_includes(c, b) {
        return Err(th.type_error(format!("superclass mismatch for class {name}")));
    }
    ivar_set_raw(c, intern("__digest_algo"), freeze(str_from(name)));
    Ok(())
}

pub fn init() {
    let f = &mut vm().builtin_features;
    f.insert("digest.so".into(), define_digest);
    f.insert("digest/md5.so".into(), |th| algo_class(th, "MD5"));
    f.insert("digest/sha1.so".into(), |th| algo_class(th, "SHA1"));
    f.insert("digest/rmd160.so".into(), |th| algo_class(th, "RMD160"));
    f.insert("digest/sha2.so".into(), |th| {
        algo_class(th, "SHA256")?;
        algo_class(th, "SHA384")?;
        algo_class(th, "SHA512")
    });
    f.insert("digest/bubblebabble.so".into(), |th| {
        require(th, "digest")?;
        let d = digest_module(th)?;
        def_s(d, "bubblebabble", 1, |th, _, a, _| { let b = bytes_arg(th, a[0])?; Ok(str_from(bubblebabble(&b))) });
        let inst = const_get_own(d, intern("Instance")).filter(|&m| is_module(m))
            .ok_or_else(|| th.type_error("Digest::Instance is not a module"))?;
        def(inst, "bubblebabble", 0, |th, s, _, b| { let v = i_digest(th, s, &[], b)?; let x = bytes_arg(th, v)?; Ok(str_from(bubblebabble(&x))) });
        let cls = const_get_own(d, intern("Class")).filter(|&c| is_class(c))
            .ok_or_else(|| th.type_error("Digest::Class is not a class"))?;
        def_s(cls, "bubblebabble", -1, |th, c, a, _| { let v = call(th, c, intern("digest"), a)?; let x = bytes_arg(th, v)?; Ok(str_from(bubblebabble(&x))) });
        Ok(())
    });
}

/// ext/digest/bubblebabble/bubblebabble.c
fn bubblebabble(d: &[u8]) -> String {
    let vowels = b"aeiouy";
    let cons = b"bcdfghklmnprstvzx";
    let mut out = String::from("x");
    let mut seed: usize = 1;
    let n = d.len();
    let mut i = 0;
    loop {
        if i >= n {
            out.push(vowels[seed % 6] as char);
            out.push(cons[16] as char);
            out.push(vowels[seed / 6] as char);
            break;
        }
        let b1 = d[i] as usize;
        out.push(vowels[(((b1 >> 6) & 3) + seed) % 6] as char);
        out.push(cons[(b1 >> 2) & 15] as char);
        out.push(vowels[((b1 & 3) + seed / 6) % 6] as char);
        if i + 1 >= n {
            break;
        }
        let b2 = d[i + 1] as usize;
        out.push(cons[(b2 >> 4) & 15] as char);
        out.push('-');
        out.push(cons[b2 & 15] as char);
        seed = (seed * 5 + b1 * 7 + b2) % 36;
        i += 2;
    }
    out.push('x');
    out
}
