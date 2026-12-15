//! OpenSSL::JDPK: stateless asymmetric / AEAD / KDF primitives under lib/openssl/pkey.rb
//! and lib/openssl.rb (pure Rust, RustCrypto). RSA arithmetic is Ruby Integer#pow; only
//! prime generation is here. EC keys are passed as raw scalars (big-endian bytes) and
//! SEC1 point encodings; ASN.1/PEM framing is Ruby (lib/openssl/asn1.rb).
use crate::util::*;
use jdruby_runtime::*;
use num_bigint::BigUint;
use num_traits::{One, Zero};

fn pk_error(th: &mut Thread, msg: &str) -> Exc {
    let o = define_module("OpenSSL");
    let p = const_get_own(o, intern("PKey")).unwrap_or(o);
    let c = const_get_own(p, intern("PKeyError")).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(c, msg))
}
fn bytes(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = expect_str(th, v)?;
    Ok(str_bytes(s).to_vec())
}
fn bin(b: &[u8]) -> Value {
    str_from_vec(b.to_vec(), ENC_BINARY)
}

// ---- primes (RSA key generation) ----
const SMALL: [u32; 54] = [
    3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167, 173, 179, 181, 191, 193, 197, 199, 211, 223, 227, 229, 233, 239, 241, 251, 257,
];
fn rand_below(n: &BigUint) -> BigUint {
    let len = ((n.bits() + 7) / 8) as usize;
    loop {
        let r = BigUint::from_bytes_be(&super::random_bytes(len)) % n;
        if r > BigUint::one() {
            return r;
        }
    }
}
pub fn probable_prime(n: &BigUint, rounds: usize) -> bool {
    let two = BigUint::from(2u32);
    if *n < two {
        return false;
    }
    for &p in SMALL.iter().chain([2u32].iter()) {
        let p = BigUint::from(p);
        if *n == p {
            return true;
        }
        if (n % &p).is_zero() {
            return false;
        }
    }
    let nm1 = n - BigUint::one();
    let mut d = nm1.clone();
    let mut s = 0;
    while (&d % &two).is_zero() {
        d >>= 1;
        s += 1;
    }
    'outer: for _ in 0..rounds {
        let a = rand_below(&nm1);
        let mut x = a.modpow(&d, n);
        if x.is_one() || x == nm1 {
            continue;
        }
        for _ in 1..s {
            x = x.modpow(&two, n);
            if x == nm1 {
                continue 'outer;
            }
        }
        return false;
    }
    true
}
fn gen_prime(bits: u64) -> BigUint {
    let len = ((bits + 7) / 8) as usize;
    loop {
        let mut b = super::random_bytes(len);
        let extra = (len as u64) * 8 - bits;
        b[0] &= 0xffu8 >> extra;
        // top two bits set (so p*q has exactly 2*bits bits), odd
        let top = 7 - extra as u32;
        b[0] |= 1u8 << top;
        if top > 0 {
            b[0] |= 1u8 << (top - 1);
        } else if len > 1 {
            b[1] |= 0x80;
        }
        b[len - 1] |= 1;
        let mut c = BigUint::from_bytes_be(&b);
        // walk forward over a few odd candidates before drawing fresh bits
        for _ in 0..64 {
            if probable_prime(&c, 24) {
                return c;
            }
            c += 2u32;
        }
    }
}

// ---- elliptic curves ----
macro_rules! curve_ops {
    ($m:ident, $c:ident) => {
        mod $m {
            use $c::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
            use $c::elliptic_curve::sec1::ToEncodedPoint;
            pub fn public(sk: &[u8]) -> Option<Vec<u8>> {
                let k = $c::SecretKey::from_slice(sk).ok()?;
                Some(k.public_key().to_encoded_point(false).as_bytes().to_vec())
            }
            pub fn point(p: &[u8], compressed: bool) -> Option<Vec<u8>> {
                let k = $c::PublicKey::from_sec1_bytes(p).ok()?;
                Some(k.to_encoded_point(compressed).as_bytes().to_vec())
            }
            pub fn sign(sk: &[u8], h: &[u8]) -> Option<Vec<u8>> {
                let k = $c::ecdsa::SigningKey::from_slice(sk).ok()?;
                let s: $c::ecdsa::Signature = k.sign_prehash(h).ok()?;
                Some(s.to_der().as_bytes().to_vec())
            }
            pub fn verify(p: &[u8], h: &[u8], der: &[u8]) -> bool {
                let Ok(k) = $c::ecdsa::VerifyingKey::from_sec1_bytes(p) else { return false };
                let Ok(s) = $c::ecdsa::Signature::from_der(der) else { return false };
                k.verify_prehash(h, &s).is_ok()
            }
            pub fn dh(sk: &[u8], p: &[u8]) -> Option<Vec<u8>> {
                let k = $c::SecretKey::from_slice(sk).ok()?;
                let q = $c::PublicKey::from_sec1_bytes(p).ok()?;
                let s = $c::ecdh::diffie_hellman(k.to_nonzero_scalar(), q.as_affine());
                Some(s.raw_secret_bytes().to_vec())
            }
            pub fn valid_scalar(sk: &[u8]) -> bool {
                $c::SecretKey::from_slice(sk).is_ok()
            }
        }
    };
}
curve_ops!(c256, p256);
curve_ops!(c384, p384);

fn curve(th: &mut Thread, v: Value) -> R<u32> {
    let s = expect_string(th, v)?;
    match s.as_str() {
        "prime256v1" | "P-256" | "secp256r1" => Ok(256),
        "secp384r1" | "P-384" => Ok(384),
        _ => Err(pk_error(th, &format!("unknown curve name ({})", s))),
    }
}

// ---- chacha20-poly1305 (RFC 8439) ----
fn chacha_xor(key: &[u8], nonce: &[u8], off: u64, data: &mut [u8]) {
    use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
    let mut c = chacha20::ChaCha20::new(key.into(), nonce.into());
    c.seek(off);
    c.apply_keystream(data);
}
fn chacha_tag(key: &[u8], nonce: &[u8], aad: &[u8], ct: &[u8]) -> Vec<u8> {
    use poly1305::universal_hash::KeyInit;
    let mut pk = [0u8; 32];
    chacha_xor(key, nonce, 0, &mut pk);
    let mut m = Vec::with_capacity(aad.len() + ct.len() + 48);
    m.extend_from_slice(aad);
    m.resize(m.len().div_ceil(16) * 16, 0);
    m.extend_from_slice(ct);
    m.resize(m.len().div_ceil(16) * 16, 0);
    m.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    m.extend_from_slice(&(ct.len() as u64).to_le_bytes());
    poly1305::Poly1305::new((&pk).into()).compute_unpadded(&m).to_vec()
}

pub fn define(m: Value) {
    let j = define_module_under(m, "JDPK");
    // prime(bits) -> Integer
    def_s(j, "prime", 1, |th, _, a, _| {
        let bits = expect_int(th, a[0])?;
        if !(16..=16384).contains(&bits) {
            return Err(th.arg_error("invalid prime size"));
        }
        Ok(int_from_big(gen_prime(bits as u64).into()))
    });
    // prime?(n, rounds)
    def_s(j, "prime?", 2, |th, _, a, _| {
        let n = big_of(a[0]);
        let r = expect_int(th, a[1])?.max(1) as usize;
        Ok(bool_v(n.sign() == num_bigint::Sign::Plus && probable_prime(n.magnitude(), r)))
    });
    def_s(j, "random", 1, |th, _, a, _| {
        let n = expect_int(th, a[0])?.max(0) as usize;
        Ok(bin(&super::random_bytes(n)))
    });
    // ec_generate(curve) -> scalar bytes
    def_s(j, "ec_generate", 1, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let n = (c / 8) as usize;
        loop {
            let b = super::random_bytes(n);
            if if c == 256 { c256::valid_scalar(&b) } else { c384::valid_scalar(&b) } {
                return Ok(bin(&b));
            }
        }
    });
    // ec_public(curve, scalar) -> uncompressed point
    def_s(j, "ec_public", 2, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let k = bytes(th, a[1])?;
        let r = if c == 256 { c256::public(&k) } else { c384::public(&k) };
        r.map(|v| bin(&v)).ok_or_else(|| pk_error(th, "invalid private key"))
    });
    // ec_point(curve, point, compressed?) -> re-encoded point (validates it)
    def_s(j, "ec_point", 3, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let p = bytes(th, a[1])?;
        let r = if c == 256 { c256::point(&p, a[2].truthy()) } else { c384::point(&p, a[2].truthy()) };
        r.map(|v| bin(&v)).ok_or_else(|| pk_error(th, "invalid point encoding"))
    });
    def_s(j, "ec_sign", 3, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let (k, h) = (bytes(th, a[1])?, bytes(th, a[2])?);
        let r = if c == 256 { c256::sign(&k, &h) } else { c384::sign(&k, &h) };
        r.map(|v| bin(&v)).ok_or_else(|| pk_error(th, "ECDSA_sign: invalid key or digest"))
    });
    def_s(j, "ec_verify", 4, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let (p, h, s) = (bytes(th, a[1])?, bytes(th, a[2])?, bytes(th, a[3])?);
        Ok(bool_v(if c == 256 { c256::verify(&p, &h, &s) } else { c384::verify(&p, &h, &s) }))
    });
    def_s(j, "ec_dh", 3, |th, _, a, _| {
        let c = curve(th, a[0])?;
        let (k, p) = (bytes(th, a[1])?, bytes(th, a[2])?);
        let r = if c == 256 { c256::dh(&k, &p) } else { c384::dh(&k, &p) };
        r.map(|v| bin(&v)).ok_or_else(|| pk_error(th, "ECDH: invalid key"))
    });
    // Ed25519
    def_s(j, "ed_public", 1, |th, _, a, _| {
        let k = bytes(th, a[0])?;
        let k: [u8; 32] = k.try_into().map_err(|_| pk_error(th, "Ed25519 private key must be 32 bytes"))?;
        Ok(bin(&ed25519_dalek::SigningKey::from_bytes(&k).verifying_key().to_bytes()))
    });
    def_s(j, "ed_sign", 2, |th, _, a, _| {
        use ed25519_dalek::Signer;
        let k = bytes(th, a[0])?;
        let k: [u8; 32] = k.try_into().map_err(|_| pk_error(th, "Ed25519 private key must be 32 bytes"))?;
        let m = bytes(th, a[1])?;
        Ok(bin(&ed25519_dalek::SigningKey::from_bytes(&k).sign(&m).to_bytes()))
    });
    def_s(j, "ed_verify", 3, |th, _, a, _| {
        use ed25519_dalek::Verifier;
        let (p, m, s) = (bytes(th, a[0])?, bytes(th, a[1])?, bytes(th, a[2])?);
        let (Ok(p), Ok(s)) = (<[u8; 32]>::try_from(p), <[u8; 64]>::try_from(s)) else { return Ok(Value::FALSE) };
        let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(&p) else { return Ok(Value::FALSE) };
        Ok(bool_v(vk.verify(&m, &ed25519_dalek::Signature::from_bytes(&s)).is_ok()))
    });
    // chacha(key32, nonce12, offset, data): keystream xor, payload counter starts at block 1
    def_s(j, "chacha", 4, |th, _, a, _| {
        let (k, n) = (bytes(th, a[0])?, bytes(th, a[1])?);
        if k.len() != 32 || n.len() != 12 {
            return Err(th.arg_error("chacha20: key must be 32 bytes and iv 12 bytes"));
        }
        let off = expect_int(th, a[2])?.max(0) as u64;
        let mut d = bytes(th, a[3])?;
        chacha_xor(&k, &n, 64 + off, &mut d);
        Ok(str_from_vec(d, ENC_BINARY))
    });
    def_s(j, "chacha_tag", 4, |th, _, a, _| {
        let (k, n, aad, ct) = (bytes(th, a[0])?, bytes(th, a[1])?, bytes(th, a[2])?, bytes(th, a[3])?);
        if k.len() != 32 || n.len() != 12 {
            return Err(th.arg_error("chacha20: key must be 32 bytes and iv 12 bytes"));
        }
        Ok(bin(&chacha_tag(&k, &n, &aad, &ct)))
    });
    // scrypt(pass, salt, N, r, p, len)
    def_s(j, "scrypt", 6, |th, _, a, _| {
        let (pw, salt) = (bytes(th, a[0])?, bytes(th, a[1])?);
        let (n, r, p, len) = (expect_int(th, a[2])?, expect_int(th, a[3])?, expect_int(th, a[4])?, expect_int(th, a[5])?);
        if n < 2 || (n & (n - 1)) != 0 || r < 1 || p < 1 || !(1..=1 << 20).contains(&len) {
            return Err(th.arg_error("invalid scrypt parameters"));
        }
        let params = scrypt::Params::new(n.trailing_zeros() as u8, r as u32, p as u32, len as usize).map_err(|e| th.arg_error(e.to_string()))?;
        let mut out = vec![0u8; len as usize];
        scrypt::scrypt(&pw, &salt, &params, &mut out).map_err(|e| th.arg_error(e.to_string()))?;
        Ok(str_from_vec(out, ENC_BINARY))
    });
    super::rsa_ops::define(j);
    let _ = BigUint::zero();
}
