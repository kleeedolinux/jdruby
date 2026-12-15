//! RSA for OpenSSL::PKey::RSA (lib/openssl/pkey.rb) on the RustCrypto `rsa` crate.
//! Every private-key operation runs here: blinded CRT exponentiation with a fault
//! check (`rsa::hazmat::rsa_decrypt_and_check`), PKCS#1 v1.5 type-2 unpadding by the
//! crate (constant time), OAEP unpadding with `subtle` (constant time, one uniform
//! error), PSS/PKCS#1 v1.5 encoding. Key generation is the crate's. Ruby keeps only
//! the object model and the PKCS#1/PKCS#8/SPKI ASN.1 framing.
//! Key handles (JDPK.rsa_key) own the crate's key types, which zeroize on drop.
use crate::digest::H;
use crate::util::*;
use jdruby_runtime::*;
use crypto_common::getrandom::SysRng as OsRng;
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BoxedUint, PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey};
use subtle::{ConditionallySelectable, ConstantTimeEq};
use zeroize::Zeroize;

struct RsaH {
    pk: RsaPublicKey,
    sk: Option<RsaPrivateKey>,
}
impl Payload for RsaH {}

/// big-endian magnitude wrapper over the crate's BoxedUint (fixed precision)
#[derive(Clone)]
struct BigUint(Vec<u8>);
impl BigUint {
    fn from_bytes_be(b: &[u8]) -> BigUint {
        let i = b.iter().position(|&x| x != 0).unwrap_or(b.len());
        BigUint(b[i..].to_vec())
    }
    fn to_bytes_be(&self) -> Vec<u8> {
        self.0.clone()
    }
    fn bits(&self) -> usize {
        match self.0.first() {
            None => 0,
            Some(&t) => self.0.len() * 8 - t.leading_zeros() as usize,
        }
    }
    fn boxed(&self, prec: u32) -> BoxedUint {
        BoxedUint::from_be_slice(&self.0, prec).expect("width")
    }
    fn of(x: &BoxedUint) -> BigUint {
        BigUint::from_bytes_be(&x.to_be_bytes())
    }
    fn vt(&self) -> BoxedUint {
        BoxedUint::from_be_slice_vartime(&self.0)
    }
}
impl Drop for BigUint {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl PartialEq for BigUint {
    fn eq(&self, o: &BigUint) -> bool {
        self.0 == o.0
    }
}
impl PartialOrd for BigUint {
    fn partial_cmp(&self, o: &BigUint) -> Option<std::cmp::Ordering> {
        Some(self.0.len().cmp(&o.0.len()).then_with(|| self.0.cmp(&o.0)))
    }
}
fn n_of<K: PublicKeyParts>(k: &K) -> BigUint {
    BigUint::from_bytes_be(&k.n_bytes())
}
mod hz {
    use super::*;
    pub fn rsa_encrypt(pk: &RsaPublicKey, m: &BigUint) -> Result<BigUint, ()> {
        let x = m.boxed(pk.n_bits_precision());
        rsa::hazmat::rsa_encrypt(pk, &x).map(|c| BigUint::of(&c)).map_err(|_| ())
    }
    pub fn rsa_decrypt_and_check(sk: &RsaPrivateKey, c: &BigUint) -> Result<BigUint, ()> {
        let x = c.boxed(sk.n_bits_precision());
        rsa::hazmat::rsa_decrypt_and_check(sk, Some(&mut OsRng), &x).map(|m| BigUint::of(&m)).map_err(|_| ())
    }
}

fn rsa_error(th: &mut Thread, msg: &str) -> Exc {
    let o = define_module("OpenSSL");
    let p = const_get_own(o, intern("PKey")).unwrap_or(o);
    let c = const_get_own(p, intern("RSAError")).or_else(|| const_get_own(p, intern("PKeyError"))).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(c, msg))
}
fn bytes(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = expect_str(th, v)?;
    Ok(str_bytes(s).to_vec())
}
fn bin(b: &[u8]) -> Value {
    str_from_vec(b.to_vec(), ENC_BINARY)
}
fn to_bu(th: &mut Thread, v: Value) -> R<BigUint> {
    let b = big_of(v);
    if b.sign() == num_bigint::Sign::Minus {
        return Err(rsa_error(th, "invalid key component"));
    }
    Ok(BigUint::from_bytes_be(&b.magnitude().to_bytes_be()))
}
fn bu_val(b: &BigUint) -> Value {
    int_from_big(num_bigint::BigInt::from_bytes_be(num_bigint::Sign::Plus, &b.to_bytes_be()))
}
fn handle(th: &mut Thread, v: Value) -> R<&'static mut RsaH> {
    typed::<RsaH>(v).ok_or_else(|| th.type_error("not an RSA key handle"))
}
fn priv_of<'a>(th: &mut Thread, h: &'a RsaH) -> R<&'a RsaPrivateKey> {
    match &h.sk {
        Some(k) => Ok(k),
        None => Err(rsa_error(th, "private key needed.")),
    }
}
fn klen(pk: &RsaPublicKey) -> usize {
    pk.size()
}
/// big-endian, left-padded to k bytes
fn i2osp(x: &BigUint, k: usize) -> Vec<u8> {
    let mut v = x.to_bytes_be();
    if v.len() < k {
        let mut o = vec![0u8; k - v.len()];
        o.append(&mut v);
        return o;
    }
    v
}
fn hash_of(th: &mut Thread, name: Value) -> R<&'static str> {
    let s = expect_string(th, name)?;
    Ok(match s.to_ascii_uppercase().replace('-', "").as_str() {
        "MD5" => "MD5",
        "SHA1" => "SHA1",
        "SHA224" => "SHA224",
        "SHA256" => "SHA256",
        "SHA384" => "SHA384",
        "SHA512" => "SHA512",
        "RIPEMD160" | "RMD160" => "RMD160",
        "SHA512256" => "SHA512-256",
        "SHA3256" => "SHA3-256",
        "SHA3384" => "SHA3-384",
        "SHA3512" => "SHA3-512",
        "SHA3224" => "SHA3-224",
        _ => return Err(rsa_error(th, &format!("unsupported digest {}", s))),
    })
}
fn digest(name: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut h = H::new(name).expect("digest");
    for p in parts {
        h.update(p);
    }
    h.finish()
}
fn mgf1(name: &str, seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 64);
    let mut i = 0u32;
    while out.len() < len {
        out.extend_from_slice(&digest(name, &[seed, &i.to_be_bytes()]));
        i += 1;
    }
    out.truncate(len);
    out
}
fn xor_into(a: &mut [u8], b: &[u8]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x ^= y;
    }
}
fn random(n: usize) -> Vec<u8> {
    super::random_bytes(n)
}

/// public op m^e mod n; m must be < n
fn raw_public(th: &mut Thread, pk: &RsaPublicKey, em: &[u8]) -> R<Vec<u8>> {
    let m = BigUint::from_bytes_be(em);
    if m >= n_of(pk) {
        return Err(rsa_error(th, "data too large for modulus"));
    }
    let c = hz::rsa_encrypt(pk, &m).map_err(|_| rsa_error(th, "rsa operation failed"))?;
    Ok(i2osp(&c, klen(pk)))
}
/// private op c^d mod n: blinded, CRT, result checked against the public key
fn raw_private(th: &mut Thread, sk: &RsaPrivateKey, c: &[u8]) -> R<Vec<u8>> {
    let k = sk.size();
    let x = BigUint::from_bytes_be(c);
    if x >= n_of(sk) {
        return Err(rsa_error(th, "data too large for modulus"));
    }
    let m = hz::rsa_decrypt_and_check(sk, &x).map_err(|_| rsa_error(th, "rsa operation failed"))?;
    Ok(i2osp(&m, k))
}

fn pad_type1(th: &mut Thread, t: &[u8], k: usize) -> R<Vec<u8>> {
    if t.len() + 11 > k {
        return Err(rsa_error(th, "data too large for key size"));
    }
    let mut em = vec![0u8, 1];
    em.resize(k - t.len() - 1, 0xff);
    em.push(0);
    em.extend_from_slice(t);
    Ok(em)
}
fn oaep_encode(th: &mut Thread, m: &[u8], k: usize, md: &str, mgf: &str, label: &[u8]) -> R<Vec<u8>> {
    let lh = digest(md, &[label]);
    let hl = lh.len();
    if k < 2 * hl + 2 || m.len() > k - 2 * hl - 2 {
        return Err(rsa_error(th, "data too large for key size"));
    }
    let mut db = lh;
    db.resize(k - m.len() - hl - 2, 0);
    db.push(1);
    db.extend_from_slice(m);
    let seed = random(hl);
    xor_into(&mut db, &mgf1(mgf, &seed, k - hl - 1));
    let mut ms = seed;
    xor_into(&mut ms, &mgf1(mgf, &db, hl));
    let mut em = vec![0u8];
    em.extend_from_slice(&ms);
    em.extend_from_slice(&db);
    Ok(em)
}
/// RFC 8017 7.1.2 step 3, constant time up to the single final branch
fn oaep_decode(th: &mut Thread, mut em: Vec<u8>, md: &str, mgf: &str, label: &[u8]) -> R<Vec<u8>> {
    let k = em.len();
    let lh = digest(md, &[label]);
    let hl = lh.len();
    if k < 2 * hl + 2 {
        em.zeroize();
        return Err(rsa_error(th, "oaep decoding error"));
    }
    let (y, rest) = em.split_at_mut(1);
    let (ms, db) = rest.split_at_mut(hl);
    let mut seed = ms.to_vec();
    xor_into(&mut seed, &mgf1(mgf, db, hl));
    let mut dbm = mgf1(mgf, &seed, k - hl - 1);
    xor_into(&mut dbm, db);
    let mut good = y[0].ct_eq(&0) & dbm[..hl].ct_eq(&lh[..]);
    let mut found = subtle::Choice::from(0);
    let mut idx = 0u32;
    for (i, b) in dbm.iter().enumerate().skip(hl) {
        let is0 = b.ct_eq(&0);
        let is1 = b.ct_eq(&1);
        let first = is1 & !found;
        idx = u32::conditional_select(&idx, &(i as u32), first);
        found |= is1;
        good &= found | is0;
    }
    good &= found;
    let ok: bool = good.into();
    let out = if ok { dbm[idx as usize + 1..].to_vec() } else { vec![] };
    seed.zeroize();
    dbm.zeroize();
    em.zeroize();
    if !ok {
        return Err(rsa_error(th, "oaep decoding error"));
    }
    Ok(out)
}

/// salt: >= 0 explicit, -1 digest length, -2 max, -3 auto (verify only)
fn pss_encode(th: &mut Thread, mh: &[u8], em_bits: usize, md: &str, mgf: &str, salt: i64) -> R<Vec<u8>> {
    let hl = mh.len();
    let em_len = em_bits.div_ceil(8);
    let sl = match salt {
        -1 => hl as i64,
        -2 | -3 => em_len as i64 - hl as i64 - 2,
        s => s,
    };
    if sl < 0 || em_len < hl + sl as usize + 2 {
        return Err(rsa_error(th, "EVP_PKEY_CTX_set_rsa_pss_saltlen: invalid salt length"));
    }
    let sl = sl as usize;
    let s = random(sl);
    let hh = digest(md, &[&[0u8; 8], mh, &s]);
    let mut db = vec![0u8; em_len - sl - hl - 2];
    db.push(1);
    db.extend_from_slice(&s);
    xor_into(&mut db, &mgf1(mgf, &hh, em_len - hl - 1));
    db[0] &= 0xffu8 >> (8 * em_len - em_bits);
    db.extend_from_slice(&hh);
    db.push(0xbc);
    Ok(db)
}
fn pss_verify(em: &[u8], mh: &[u8], em_bits: usize, md: &str, mgf: &str, salt: i64) -> bool {
    let hl = mh.len();
    let em_len = em_bits.div_ceil(8);
    if em.len() != em_len || em_len < hl + 2 || em[em_len - 1] != 0xbc {
        return false;
    }
    let mask = 0xffu8 >> (8 * em_len - em_bits);
    let (mdb, rest) = em.split_at(em_len - hl - 1);
    let hh = &rest[..hl];
    if mdb[0] & !mask != 0 {
        return false;
    }
    let mut db = mdb.to_vec();
    xor_into(&mut db, &mgf1(mgf, hh, em_len - hl - 1));
    db[0] &= mask;
    let Some(i) = db.iter().position(|&b| b != 0) else { return false };
    if db[i] != 1 {
        return false;
    }
    let s = &db[i + 1..];
    let want = match salt {
        -1 => Some(hl),
        -2 => Some(em_len - hl - 2),
        -3 => None,
        x if x >= 0 => Some(x as usize),
        _ => return false,
    };
    if want.is_some_and(|w| w != s.len()) {
        return false;
    }
    bool::from(digest(md, &[&[0u8; 8], mh, s]).ct_eq(hh))
}

fn opt_str(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    if v.is_nil() { Ok(vec![]) } else { bytes(th, v) }
}

pub fn define(j: Value) {
    // rsa_key(n, e, d|nil, p|nil, q|nil) -> handle
    def_s(j, "rsa_key", 5, |th, _, a, _| {
        let (n, e) = (to_bu(th, a[0])?, to_bu(th, a[1])?);
        // OpenSSL accepts 512-bit moduli (security level 0/1 legacy); the crate's floor is 1024
        let pk = RsaPublicKey::new_with_size_limits(n.vt(), e.vt(), 512..=16384).map_err(|x| rsa_error(th, &format!("invalid RSA public key: {}", x)))?;
        let sk = if a[2].is_nil() {
            None
        } else {
            let d = to_bu(th, a[2])?;
            let primes = if a[3].is_nil() || a[4].is_nil() { vec![] } else { vec![to_bu(th, a[3])?.vt(), to_bu(th, a[4])?.vt()] };
            let k = RsaPrivateKey::from_components(n.vt(), e.vt(), d.vt(), primes).map_err(|x| rsa_error(th, &format!("invalid RSA private key: {}", x)))?;
            Some(k)
        };
        Ok(typed_new(vm().c.object, Kind::Struct, Box::new(RsaH { pk, sk })))
    });
    // rsa_generate(bits, e) -> [n, e, d, p, q, dmp1, dmq1, iqmp]
    def_s(j, "rsa_generate", 2, |th, _, a, _| {
        let bits = expect_int(th, a[0])?;
        if !(512..=16384).contains(&bits) {
            return Err(rsa_error(th, "invalid key size"));
        }
        let e = to_bu(th, a[1])?;
        let r = if bits < 1024 {
            RsaPrivateKey::new_with_exp_unchecked(&mut OsRng, bits as usize, e.vt())
        } else {
            RsaPrivateKey::new_with_exp(&mut OsRng, bits as usize, e.vt())
        };
        let k = r.map_err(|x| rsa_error(th, &format!("key generation failed: {}", x)))?;
        let pr = k.primes();
        let (Some(dp), Some(dq), Some(qi)) = (k.dp(), k.dq(), k.crt_coefficient()) else {
            return Err(rsa_error(th, "key generation failed"));
        };
        if pr.len() != 2 {
            return Err(rsa_error(th, "key generation failed"));
        }
        let parts = [n_of(&k), BigUint::of(k.e()), BigUint::of(k.d()), BigUint::of(pr[0].as_ref()), BigUint::of(pr[1].as_ref()), BigUint::of(dp), BigUint::of(dq), BigUint::of(&qi)];
        let v: Vec<Value> = parts.iter().map(bu_val).collect();
        Ok(ary_from_slice(&v))
    });
    // rsa_public_encrypt(h, data, pad, md, mgf, label); pad 1 pkcs1, 3 none, 4 oaep
    def_s(j, "rsa_public_encrypt", 6, |th, _, a, _| {
        let pk = handle(th, a[0])?.pk.clone();
        let m = bytes(th, a[1])?;
        let k = klen(&pk);
        let em = match expect_int(th, a[2])? {
            1 => {
                if m.len() + 11 > k {
                    return Err(rsa_error(th, "data too large for key size"));
                }
                let mut em = vec![0u8, 2];
                while em.len() < k - m.len() - 1 {
                    em.extend(random(k - m.len() - 1 - em.len()).into_iter().filter(|&b| b != 0));
                }
                em.truncate(k - m.len() - 1);
                em.push(0);
                em.extend_from_slice(&m);
                em
            }
            3 => {
                if m.len() != k {
                    return Err(rsa_error(th, "data too small for key size"));
                }
                m
            }
            4 => {
                let (md, mgf, label) = (hash_of(th, a[3])?, hash_of(th, a[4])?, opt_str(th, a[5])?);
                oaep_encode(th, &m, k, md, mgf, &label)?
            }
            _ => return Err(rsa_error(th, "unknown padding type")),
        };
        Ok(bin(&raw_public(th, &pk, &em)?))
    });
    // rsa_private_decrypt(h, data, pad, md, mgf, label)
    def_s(j, "rsa_private_decrypt", 6, |th, _, a, _| {
        let h = handle(th, a[0])?;
        let sk = priv_of(th, h)?;
        let c = bytes(th, a[1])?;
        let k = sk.size();
        if c.len() > k {
            return Err(rsa_error(th, "data greater than mod len"));
        }
        match expect_int(th, a[2])? {
            1 => {
                // the crate's PKCS#1 v1.5 decryption: blinded, constant-time unpadding
                let mut cc = vec![0u8; k - c.len()];
                cc.extend_from_slice(&c);
                sk.decrypt_blinded(&mut OsRng, rsa::Pkcs1v15Encrypt, &cc).map(|m| bin(&m)).map_err(|_| rsa_error(th, "padding check failed"))
            }
            3 => Ok(bin(&raw_private(th, sk, &c)?)),
            4 => {
                let (md, mgf, label) = (hash_of(th, a[3])?, hash_of(th, a[4])?, opt_str(th, a[5])?);
                let em = raw_private(th, sk, &c)?;
                Ok(bin(&oaep_decode(th, em, md, mgf, &label)?))
            }
            _ => Err(rsa_error(th, "unknown padding type")),
        }
    });
    // rsa_private_encrypt(h, data, pad): PKCS#1 v1.5 type 1 (= signature of a DigestInfo) or none
    def_s(j, "rsa_private_encrypt", 3, |th, _, a, _| {
        let h = handle(th, a[0])?;
        let sk = priv_of(th, h)?;
        let t = bytes(th, a[1])?;
        let k = sk.size();
        let em = match expect_int(th, a[2])? {
            1 => pad_type1(th, &t, k)?,
            3 => {
                if t.len() != k {
                    return Err(rsa_error(th, "data too small for key size"));
                }
                t
            }
            _ => return Err(rsa_error(th, "unknown padding type")),
        };
        Ok(bin(&raw_private(th, sk, &em)?))
    });
    // rsa_public_decrypt(h, data, pad)
    def_s(j, "rsa_public_decrypt", 3, |th, _, a, _| {
        let pk = handle(th, a[0])?.pk.clone();
        let c = bytes(th, a[1])?;
        let k = klen(&pk);
        if c.len() > k {
            return Err(rsa_error(th, "data greater than mod len"));
        }
        let em = raw_public(th, &pk, &c)?;
        match expect_int(th, a[2])? {
            3 => Ok(bin(&em)),
            1 => {
                let bad = || em[0] != 0 || em[1] != 1;
                let i = em.iter().skip(2).position(|&b| b != 0xff).map(|i| i + 2);
                match i {
                    Some(i) if !bad() && i >= 10 && em[i] == 0 => Ok(bin(&em[i + 1..])),
                    _ => Err(rsa_error(th, "padding check failed")),
                }
            }
            _ => Err(rsa_error(th, "unknown padding type")),
        }
    });
    // rsa_verify_pkcs1(h, digestinfo_t, sig) -> bool (strict re-encoding comparison)
    def_s(j, "rsa_verify_pkcs1", 3, |th, _, a, _| {
        let pk = handle(th, a[0])?.pk.clone();
        let (t, sig) = (bytes(th, a[1])?, bytes(th, a[2])?);
        let k = klen(&pk);
        if sig.len() != k || t.len() + 11 > k {
            return Ok(Value::FALSE);
        }
        let s = BigUint::from_bytes_be(&sig);
        if s >= n_of(&pk) {
            return Ok(Value::FALSE);
        }
        let Ok(c) = hz::rsa_encrypt(&pk, &s) else { return Ok(Value::FALSE) };
        let em = i2osp(&c, k);
        let want = pad_type1(th, &t, k)?;
        Ok(bool_v(bool::from(em.ct_eq(&want))))
    });
    // rsa_sign_pss(h, md, mhash, salt, mgf)
    def_s(j, "rsa_sign_pss", 5, |th, _, a, _| {
        let h = handle(th, a[0])?;
        let sk = priv_of(th, h)?;
        let (md, mh, salt, mgf) = (hash_of(th, a[1])?, bytes(th, a[2])?, expect_int(th, a[3])?, hash_of(th, a[4])?);
        let em_bits = n_of(sk).bits() - 1;
        let em = pss_encode(th, &mh, em_bits, md, mgf, if salt == -3 { -2 } else { salt })?;
        Ok(bin(&raw_private(th, sk, &em)?))
    });
    // rsa_verify_pss(h, md, mhash, sig, salt, mgf) -> bool
    def_s(j, "rsa_verify_pss", 6, |th, _, a, _| {
        let pk = handle(th, a[0])?.pk.clone();
        let (md, mh, sig, salt, mgf) = (hash_of(th, a[1])?, bytes(th, a[2])?, bytes(th, a[3])?, expect_int(th, a[4])?, hash_of(th, a[5])?);
        let k = klen(&pk);
        if sig.len() != k {
            return Ok(Value::FALSE);
        }
        let s = BigUint::from_bytes_be(&sig);
        if s >= n_of(&pk) {
            return Ok(Value::FALSE);
        }
        let Ok(c) = hz::rsa_encrypt(&pk, &s) else { return Ok(Value::FALSE) };
        let em_bits = n_of(&pk).bits() - 1;
        let em = i2osp(&c, em_bits.div_ceil(8));
        Ok(bool_v(pss_verify(&em, &mh, em_bits, md, mgf, salt)))
    });
}
