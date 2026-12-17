//! Small fast hasher for runtime-internal tables keyed by words.
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);
const K: u64 = 0x517c_c1b7_2722_0a95;
impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(w));
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(K);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}
pub type FxBuild = BuildHasherDefault<FxHasher>;
pub type FxHashMap<K, V> = std::collections::HashMap<K, V, FxBuild>;
pub type FxHashSet<K> = std::collections::HashSet<K, FxBuild>;

/// Byte-string hash used for `String#hash` and symbol interning (FNV-1a + mix).
pub fn hash_bytes(b: &[u8]) -> u64 {
    // cg27: 8 bytes per step (was byte-at-a-time FNV-1a: String#hash and
    // every String Hash key; 22% of fstr_frozen). In-process values only.
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (b.len() as u64).wrapping_mul(K);
    let mut c = b.chunks_exact(8);
    for w in &mut c {
        let x = u64::from_le_bytes(w.try_into().unwrap());
        h = (h ^ x).wrapping_mul(K).rotate_left(31);
    }
    let r = c.remainder();
    if !r.is_empty() {
        // cpx4: the zero-padded little-endian tail from 4/2/1-byte loads (same
        // value as copying into a zeroed [u8; 8]; the copy was a memmove call)
        let (n, mut x, mut o) = (r.len(), 0u64, 0usize);
        if n & 4 != 0 {
            x = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as u64;
            o = 4;
        }
        if n & 2 != 0 {
            x |= (u16::from_le_bytes([r[o], r[o + 1]]) as u64) << (o * 8);
            o += 2;
        }
        if n & 1 != 0 {
            x |= (r[o] as u64) << (o * 8);
        }
        h = (h ^ x).wrapping_mul(K).rotate_left(31);
    }
    mix(h)
}
#[inline]
pub fn mix(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h
}
