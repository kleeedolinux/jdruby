//! "openssl.so" subset: OpenSSL::Digest, OpenSSL::HMAC, OpenSSL::Random and
//! OpenSSL::PKCS5/KDF.pbkdf2_hmac on the RustCrypto hashers of digest.rs (no
//! system OpenSSL). The Ruby wrapper in lib/openssl.rb also uses tls.rs.
#[path = "openssl_pk.rs"]
mod pk;
#[path = "openssl_rsa.rs"]
mod rsa_ops;
use crate::digest::H;
use crate::util::*;
use jdruby_runtime::*;

fn algo_name(s: &str) -> Option<&'static str> {
    Some(match s.to_ascii_uppercase().replace('-', "").as_str() {
        "MD5" => "MD5",
        "SHA1" => "SHA1",
        "SHA256" => "SHA256",
        "SHA384" => "SHA384",
        "SHA512" => "SHA512",
        "RIPEMD160" | "RMD160" => "RMD160",
        "SHA224" => "SHA224",
        "SHA512256" => "SHA512-256",
        "SHA512224" => "SHA512-224",
        "SHA3224" => "SHA3-224",
        "SHA3256" => "SHA3-256",
        "SHA3384" => "SHA3-384",
        "SHA3512" => "SHA3-512",
        _ => return None,
    })
}
struct Dg {
    name: &'static str,
    h: H,
}
impl Payload for Dg {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Dg { name: self.name, h: self.h.clone() }))
    }
}
struct Hm {
    name: &'static str,
    key: Vec<u8>,
    inner: H,
}
impl Payload for Hm {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Hm { name: self.name, key: self.key.clone(), inner: self.inner.clone() }))
    }
}
fn ossl() -> Value {
    define_module("OpenSSL")
}
fn err_class(n: &str) -> Value {
    let m = ossl();
    const_get_own(m, intern(n)).unwrap_or(vm().c.runtime_error)
}
fn bytes(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = expect_str(th, v)?;
    Ok(str_bytes(s).to_vec())
}
/// a digest name String or an OpenSSL::Digest instance
fn digest_arg(th: &mut Thread, v: Value) -> R<&'static str> {
    if let Some(d) = typed::<Dg>(v) {
        return Ok(d.name);
    }
    // ossl_evp_get_digestbyname: a Digest instance or a String (StringValueCStr: to_str only)
    let s = if is_string(v) {
        str_lossy(v)
    } else if respond_to(v, intern("to_str"), true) {
        let x = call(th, v, intern("to_str"), &[])?;
        str_lossy(x)
    } else {
        return Err(th.type_error(&format!("no implicit conversion of {} into String", if v.is_nil() { "nil".to_string() } else { class_name(class_of(v)) })));
    };
    algo_name(&s).ok_or_else(|| {
        let c = const_get_own(const_get_own(ossl(), intern("Digest")).unwrap_or(vm().c.object), intern("DigestError")).unwrap_or(vm().c.runtime_error);
        raise_value(th, exc_new(c, &format!("Unsupported digest algorithm ({}).: unknown object name", s)))
    })
}
fn dg(th: &mut Thread, v: Value) -> R<&'static mut Dg> {
    typed::<Dg>(v).ok_or_else(|| th.type_error("uninitialized OpenSSL::Digest"))
}
fn hm(th: &mut Thread, v: Value) -> R<&'static mut Hm> {
    typed::<Hm>(v).ok_or_else(|| th.type_error("uninitialized OpenSSL::HMAC"))
}
fn hmac_init(name: &'static str, key: &[u8]) -> (Vec<u8>, H) {
    let mut h = H::new(name).unwrap();
    let bl = h.block_len();
    let mut k = if key.len() > bl {
        let mut t = H::new(name).unwrap();
        t.update(key);
        t.finish()
    } else {
        key.to_vec()
    };
    k.resize(bl, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    h.update(&ipad);
    (k, h)
}
fn hmac_final(name: &'static str, k: &[u8], inner: &H) -> Vec<u8> {
    let ih = inner.finish();
    let mut o = H::new(name).unwrap();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    o.update(&opad);
    o.update(&ih);
    o.finish()
}
fn hmac_once(name: &'static str, key: &[u8], data: &[u8]) -> Vec<u8> {
    let (k, mut h) = hmac_init(name, key);
    h.update(data);
    hmac_final(name, &k, &h)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}
fn random_bytes(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let mut off = 0;
    while off < n {
        // OS CSPRNG; never return a partially filled (zero) buffer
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
fn pbkdf2(name: &'static str, pass: &[u8], salt: &[u8], iter: usize, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut block = 1u32;
    while out.len() < len {
        let mut s = salt.to_vec();
        s.extend_from_slice(&block.to_be_bytes());
        let mut u = hmac_once(name, pass, &s);
        let mut t = u.clone();
        for _ in 1..iter {
            u = hmac_once(name, pass, &u);
            for (a, b) in t.iter_mut().zip(&u) {
                *a ^= b;
            }
        }
        out.extend_from_slice(&t);
        block += 1;
    }
    out.truncate(len);
    out
}

fn define(th: &mut Thread) -> R<()> {
    require(th, "digest")?;
    crate::tls::define(th)?;
    let m = ossl();
    let oe = define_class_under(m, "OpenSSLError", vm().c.standard_error);
    const_set(m, intern("OPENSSL_VERSION"), str_from("OpenSSL 3.0.0 (jdruby RustCrypto subset)"));
    const_set(m, intern("OPENSSL_LIBRARY_VERSION"), str_from("OpenSSL 3.0.0 (jdruby RustCrypto subset)"));
    const_set(m, intern("OPENSSL_VERSION_NUMBER"), fix(0x30000000));
    const_set(m, intern("OPENSSL_FIPS"), Value::FALSE);
    def_s(m, "fixed_length_secure_compare", 2, |th, _, a, _| {
        let (x, y) = (bytes(th, a[0])?, bytes(th, a[1])?);
        if x.len() != y.len() {
            return Err(th.arg_error("inputs must be of equal length"));
        }
        use subtle::ConstantTimeEq;
        Ok(bool_v(bool::from(x.ct_eq(&y))))
    });
    // Digest < ::Digest::Class
    let dclass = const_get_own(const_get_own(vm().c.object, intern("Digest")).unwrap(), intern("Class")).unwrap();
    let d = define_class_under(m, "Digest", dclass);
    define_class_under(d, "DigestError", oe);
    cdata(d).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::new(Dg { name: "SHA256", h: H::new("SHA256").unwrap() }))));
    def_private(d, "initialize", -1, |th, s, a, _| {
        check_args(th, a, 1, 2)?;
        let name = digest_arg(th, a[0])?;
        let x = dg(th, s)?;
        x.name = name;
        x.h = H::new(name).unwrap();
        if let Some(&data) = a.get(1) {
            if !data.is_nil() {
                let b = bytes(th, data)?;
                dg(th, s)?.h.update(&b);
            }
        }
        Ok(s)
    });
    def(d, "initialize_copy", 1, |th, s, a, _| { let o = dg(th, a[0])?; let (n, h) = (o.name, o.h.clone()); let x = dg(th, s)?; x.name = n; x.h = h; Ok(s) });
    def(d, "reset", 0, |th, s, _, _| { let x = dg(th, s)?; x.h = H::new(x.name).unwrap(); Ok(s) });
    let upd: RFn = |th, s, a, _| { let b = bytes(th, a[0])?; dg(th, s)?.h.update(&b); Ok(s) };
    def(d, "update", 1, upd);
    def(d, "<<", 1, upd);
    def_private(d, "finish", -1, |th, s, _, _| { let x = dg(th, s)?; Ok(str_from_vec(x.h.finish(), ENC_BINARY)) });
    def(d, "digest_length", 0, |th, s, _, _| Ok(usz(dg(th, s)?.h.digest_len())));
    def(d, "block_length", 0, |th, s, _, _| Ok(usz(dg(th, s)?.h.block_len())));
    def(d, "name", 0, |th, s, _, _| { let n = dg(th, s)?.name; Ok(str_from(if n == "RMD160" { "RIPEMD160" } else { n })) });
    // HMAC
    let h = define_class_under(m, "HMAC", vm().c.object);
    define_class_under(m, "HMACError", oe);
    cdata(h).alloc = Some(|_, c| { let (k, i) = hmac_init("SHA256", b""); Ok(typed_new(c, Kind::Struct, Box::new(Hm { name: "SHA256", key: k, inner: i }))) });
    def_private(h, "initialize", 2, |th, s, a, _| {
        let key = bytes(th, a[0])?;
        let name = digest_arg(th, a[1])?;
        let (k, i) = hmac_init(name, &key);
        let x = hm(th, s)?;
        x.name = name;
        x.key = k;
        x.inner = i;
        Ok(s)
    });
    def(h, "initialize_copy", 1, |th, s, a, _| { let o = hm(th, a[0])?; let (n, k, i) = (o.name, o.key.clone(), o.inner.clone()); let x = hm(th, s)?; x.name = n; x.key = k; x.inner = i; Ok(s) });
    let hupd: RFn = |th, s, a, _| { let b = bytes(th, a[0])?; hm(th, s)?.inner.update(&b); Ok(s) };
    def(h, "update", 1, hupd);
    def(h, "<<", 1, hupd);
    def(h, "digest", 0, |th, s, _, _| { let x = hm(th, s)?; Ok(str_from_vec(hmac_final(x.name, &x.key, &x.inner), ENC_BINARY)) });
    def(h, "hexdigest", 0, |th, s, _, _| { let x = hm(th, s)?; Ok(str_from(hex(&hmac_final(x.name, &x.key, &x.inner)))) });
    def(h, "reset", 0, |th, s, _, _| {
        let x = hm(th, s)?;
        let mut i = H::new(x.name).unwrap();
        let ipad: Vec<u8> = x.key.iter().map(|b| b ^ 0x36).collect();
        i.update(&ipad);
        x.inner = i;
        Ok(s)
    });
    def_s(h, "digest", 3, |th, _, a, _| { let n = digest_arg(th, a[0])?; let (k, dta) = (bytes(th, a[1])?, bytes(th, a[2])?); Ok(str_from_vec(hmac_once(n, &k, &dta), ENC_BINARY)) });
    def_s(h, "hexdigest", 3, |th, _, a, _| { let n = digest_arg(th, a[0])?; let (k, dta) = (bytes(th, a[1])?, bytes(th, a[2])?); Ok(str_from(hex(&hmac_once(n, &k, &dta)))) });
    // Random
    let r = define_module_under(m, "Random");
    def_s(r, "random_bytes", 1, |th, _, a, _| { let n = expect_int(th, a[0])?; if n < 0 { return Err(th.arg_error("negative string size (or size too big)")); } Ok(str_from_vec(random_bytes(n as usize), ENC_BINARY)) });
    // PKCS5 / KDF
    let pb: RFn = |th, _, a, _| {
        // pbkdf2_hmac(pass, salt:, iterations:, length:, hash:) or (pass, salt, iter, keylen, digest)
        let (a, kw) = kwargs(th, a);
        let names = ["salt", "iterations", "length", "hash"];
        let (pass, salt, iter, len, dgv) = if kw.is_some() || a.len() == 1 {
            check_args(th, &a, 1, 1)?;
            let mut got = [Value::NIL; 4];
            let mut missing = vec![];
            for (i, n) in names.iter().enumerate() {
                match kw_get(th, kw, n)? {
                    Some(v) => got[i] = v,
                    None => missing.push(format!(":{}", n)),
                }
            }
            if !missing.is_empty() {
                let w = if missing.len() == 1 { "keyword" } else { "keywords" };
                return Err(th.arg_error(format!("missing {}: {}", w, missing.join(", "))));
            }
            (a[0], got[0], got[1], got[2], got[3])
        } else {
            check_args(th, &a, 5, 5)?;
            (a[0], a[1], a[2], a[3], a[4])
        };
        let n = digest_arg(th, dgv)?;
        let (p, s) = (bytes(th, pass)?, bytes(th, salt)?);
        let (it, ln) = (expect_int(th, iter)?, expect_int(th, len)?);
        if it < 1 {
            let kdf = const_get_own(ossl(), intern("KDF")).unwrap_or(ossl());
            let c = const_get_own(kdf, intern("KDFError")).unwrap_or(vm().c.runtime_error);
            return Err(raise_value(th, exc_new(c, "PKCS5_PBKDF2_HMAC: invalid iteration count")));
        }
        if ln < 0 {
            return Err(th.arg_error("negative string size (or size too big)"));
        }
        let (it, ln) = (it as usize, ln as usize);
        Ok(str_from_vec(pbkdf2(n, &p, &s, it, ln), ENC_BINARY))
    };
    let p5 = define_module_under(m, "PKCS5");
    def_s(p5, "pbkdf2_hmac", -1, pb);
    let kdf = define_module_under(m, "KDF");
    define_class_under(kdf, "KDFError", oe);
    def_s(kdf, "pbkdf2_hmac", -1, pb);
    define_cipher(m);
    pk::define(m);
    Ok(())
}

/// AES and the GCM/CTR/CBC building blocks for OpenSSL::Cipher (lib/openssl.rb holds
/// the Cipher API). The block cipher is RustCrypto `aes` (AES-NI when available, else
/// constant-time fixslicing: no secret-indexed tables); GHASH below is branch-free.
/// Checked against NIST vectors in tests/stdlib/openssl_cipher.rb.
mod aes {
    use ::aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
    pub enum Aes {
        A128(::aes::Aes128),
        A192(::aes::Aes192),
        A256(::aes::Aes256),
    }
    impl Aes {
        pub fn new(key: &[u8]) -> Option<Aes> {
            Some(match key.len() {
                16 => Aes::A128(::aes::Aes128::new_from_slice(key).ok()?),
                24 => Aes::A192(::aes::Aes192::new_from_slice(key).ok()?),
                32 => Aes::A256(::aes::Aes256::new_from_slice(key).ok()?),
                _ => return None,
            })
        }
        pub fn encrypt(&self, b: &mut [u8; 16]) {
            let g = ::aes::Block::from_mut_slice(b);
            match self {
                Aes::A128(k) => k.encrypt_block(g),
                Aes::A192(k) => k.encrypt_block(g),
                Aes::A256(k) => k.encrypt_block(g),
            }
        }
        pub fn decrypt(&self, b: &mut [u8; 16]) {
            let g = ::aes::Block::from_mut_slice(b);
            match self {
                Aes::A128(k) => k.decrypt_block(g),
                Aes::A192(k) => k.decrypt_block(g),
                Aes::A256(k) => k.decrypt_block(g),
            }
        }
    }
    fn blk(s: &[u8]) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[..s.len()].copy_from_slice(s);
        b
    }
    /// Counter-mode keystream XOR starting `offset` bytes into the stream of
    /// counter block `ctr0`; `inc32`: increment only the low 32 bits (GCM),
    /// else the whole 128-bit block (OpenSSL's CTR mode).
    pub fn ctr_xor(a: &Aes, ctr0: &[u8; 16], offset: u64, data: &[u8], inc32: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        let mut blkno = offset / 16;
        let mut skip = (offset % 16) as usize;
        let mut i = 0;
        while i < data.len() {
            let mut c = *ctr0;
            if inc32 {
                let lo = u32::from_be_bytes([c[12], c[13], c[14], c[15]]).wrapping_add(blkno as u32);
                c[12..].copy_from_slice(&lo.to_be_bytes());
            } else {
                c = u128::from_be_bytes(c).wrapping_add(blkno as u128).to_be_bytes();
            }
            a.encrypt(&mut c);
            while skip < 16 && i < data.len() {
                out.push(data[i] ^ c[skip]);
                skip += 1;
                i += 1;
            }
            skip = 0;
            blkno += 1;
        }
        out
    }
    fn gf_mul(x: u128, y: u128) -> u128 {
        let r: u128 = 0xe1 << 120;
        let mut z = 0u128;
        let mut v = y;
        // branch-free: masks instead of tests on the (secret) bits of H and the data
        for i in (0..128).rev() {
            z ^= v & 0u128.wrapping_sub((x >> i) & 1);
            v = (v >> 1) ^ (r & 0u128.wrapping_sub(v & 1));
        }
        z
    }
    fn ghash(h: u128, aad: &[u8], ct: &[u8]) -> u128 {
        let mut y = 0u128;
        for part in [aad, ct] {
            for c in part.chunks(16) {
                y = gf_mul(y ^ u128::from_be_bytes(blk(c)), h);
            }
        }
        let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
        gf_mul(y ^ lens, h)
    }
    /// GCM pre-counter block J0 and hash key H for `iv`.
    pub fn gcm_j0(a: &Aes, iv: &[u8]) -> ([u8; 16], u128) {
        let mut hb = [0u8; 16];
        a.encrypt(&mut hb);
        let h = u128::from_be_bytes(hb);
        let j0 = if iv.len() == 12 {
            let mut j = [0u8; 16];
            j[..12].copy_from_slice(iv);
            j[15] = 1;
            j
        } else {
            ghash(h, &[], iv).to_be_bytes()
        };
        (j0, h)
    }
    /// first counter block of the payload: inc32(J0)
    pub fn gcm_ctr1(j0: &[u8; 16]) -> [u8; 16] {
        let mut c = *j0;
        let lo = u32::from_be_bytes([c[12], c[13], c[14], c[15]]).wrapping_add(1);
        c[12..].copy_from_slice(&lo.to_be_bytes());
        c
    }
    pub fn gcm_tag(a: &Aes, iv: &[u8], aad: &[u8], ct: &[u8]) -> [u8; 16] {
        let (j0, h) = gcm_j0(a, iv);
        let s = ghash(h, aad, ct);
        let mut e = j0;
        a.encrypt(&mut e);
        (u128::from_be_bytes(e) ^ s).to_be_bytes()
    }
}

fn aes_key(th: &mut Thread, k: Value) -> R<aes::Aes> {
    let kb = bytes(th, k)?;
    aes::Aes::new(&kb).ok_or_else(|| th.arg_error("key must be 16, 24 or 32 bytes"))
}
fn block16(th: &mut Thread, v: Value) -> R<[u8; 16]> {
    let b = bytes(th, v)?;
    if b.len() != 16 {
        return Err(th.arg_error("block must be 16 bytes"));
    }
    let mut o = [0u8; 16];
    o.copy_from_slice(&b);
    Ok(o)
}
/// OpenSSL::JDCipher: stateless AES primitives under lib/openssl.rb's OpenSSL::Cipher.
fn define_cipher(m: Value) {
    let jc = define_module_under(m, "JDCipher");
    // ecb(encrypt?, key, data): data a multiple of 16 bytes
    def_s(jc, "ecb", 3, |th, _, a, _| {
        let k = aes_key(th, a[1])?;
        let d = bytes(th, a[2])?;
        let mut out = Vec::with_capacity(d.len());
        for c in d.chunks_exact(16) {
            let mut b = [0u8; 16];
            b.copy_from_slice(c);
            if a[0].truthy() {
                k.encrypt(&mut b)
            } else {
                k.decrypt(&mut b)
            }
            out.extend_from_slice(&b);
        }
        Ok(str_from_vec(out, ENC_BINARY))
    });
    // cbc(encrypt?, key, iv16, data): data a multiple of 16 bytes
    def_s(jc, "cbc", 4, |th, _, a, _| {
        let k = aes_key(th, a[1])?;
        let mut prev = block16(th, a[2])?;
        let d = bytes(th, a[3])?;
        let mut out = Vec::with_capacity(d.len());
        for c in d.chunks_exact(16) {
            let mut b = [0u8; 16];
            b.copy_from_slice(c);
            if a[0].truthy() {
                for i in 0..16 {
                    b[i] ^= prev[i];
                }
                k.encrypt(&mut b);
                prev = b;
            } else {
                let ct = b;
                k.decrypt(&mut b);
                for i in 0..16 {
                    b[i] ^= prev[i];
                }
                prev = ct;
            }
            out.extend_from_slice(&b);
        }
        Ok(str_from_vec(out, ENC_BINARY))
    });
    // ctr(key, counter16, offset, data, inc32)
    def_s(jc, "ctr", 5, |th, _, a, _| {
        let k = aes_key(th, a[0])?;
        let c = block16(th, a[1])?;
        let off = expect_int(th, a[2])?.max(0) as u64;
        let d = bytes(th, a[3])?;
        Ok(str_from_vec(aes::ctr_xor(&k, &c, off, &d, a[4].truthy()), ENC_BINARY))
    });
    // gcm_ctr1(key, iv) -> the first payload counter block
    def_s(jc, "gcm_ctr1", 2, |th, _, a, _| {
        let k = aes_key(th, a[0])?;
        let iv = bytes(th, a[1])?;
        let (j0, _) = aes::gcm_j0(&k, &iv);
        Ok(str_from_vec(aes::gcm_ctr1(&j0).to_vec(), ENC_BINARY))
    });
    // gcm_tag(key, iv, aad, ciphertext) -> 16-byte tag
    def_s(jc, "gcm_tag", 4, |th, _, a, _| {
        let k = aes_key(th, a[0])?;
        let (iv, aad, ct) = (bytes(th, a[1])?, bytes(th, a[2])?, bytes(th, a[3])?);
        Ok(str_from_vec(aes::gcm_tag(&k, &iv, &aad, &ct).to_vec(), ENC_BINARY))
    });
}

pub fn init() {
    vm().builtin_features.insert("openssl.so".into(), define);
    // Bootsnap may resolve a bare openssl.so to a separate gem's absolute
    // path before Kernel#require runs. Always pair our wrapper with its
    // own primitives and share the canonical loaded feature in both orders.
    vm().builtin_features.insert("jdruby/openssl_native.so".into(), |th| {
        crate::kernel::builtin_so(th, "openssl.so", define).map(|_| ())
    });
}
