//! `Value`: one 64-bit word. Tagging is bit-identical to CRuby on x86_64 /
//! aarch64 (flonum build), so C extensions compiled against our `ruby.h` and
//! people who know CRuby internals see the layout they expect.
//!
//! ```text
//! ....0000 0000  false          (0x00)
//! ....0000 0100  nil            (0x04)
//! ....0001 0100  true           (0x14)
//! ....0010 0100  undef          (0x24)  never visible to Ruby code
//! .......... 1   fixnum         (63-bit signed, value << 1 | 1)
//! ......... 10   flonum         (unboxed double, no allocation)
//! ....0000 1100  static symbol  (id << 8 | 0x0c)
//! ........ 000   heap pointer   (8-byte aligned `*mut Header`)
//! ```
//!
//! `UNDEF` doubles as the exception sentinel: every compiled function and every
//! runtime entry point that returns `Value` returns `UNDEF` when a Ruby
//! exception (or a non-local `break`/`return`/`throw`) is pending on the
//! thread. Callers test one word and branch; there is no unwinder on the fast
//! path and no landing pads through Rust frames.

use crate::object::Header;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Value(pub u64);

pub const FALSE_BITS: u64 = 0x00;
pub const NIL_BITS: u64 = 0x04;
pub const TRUE_BITS: u64 = 0x14;
pub const UNDEF_BITS: u64 = 0x24;

pub const FIXNUM_FLAG: u64 = 0x01;
pub const FLONUM_MASK: u64 = 0x03;
pub const FLONUM_FLAG: u64 = 0x02;
pub const SYMBOL_MASK: u64 = 0xff;
pub const SYMBOL_FLAG: u64 = 0x0c;
pub const SYMBOL_SHIFT: u32 = 8;
pub const IMMEDIATE_MASK: u64 = 0x07;

pub const FIXNUM_MAX: i64 = i64::MAX >> 1;
pub const FIXNUM_MIN: i64 = i64::MIN >> 1;

const FLONUM_ZERO: u64 = 0x8000_0000_0000_0002;

impl Value {
    pub const FALSE: Value = Value(FALSE_BITS);
    pub const NIL: Value = Value(NIL_BITS);
    pub const TRUE: Value = Value(TRUE_BITS);
    pub const UNDEF: Value = Value(UNDEF_BITS);

    #[inline(always)]
    pub const fn bits(self) -> u64 {
        self.0
    }
    #[inline(always)]
    pub const fn from_bool(b: bool) -> Value {
        if b { Value::TRUE } else { Value::FALSE }
    }
    /// Ruby truthiness: everything except `nil` and `false`.
    #[inline(always)]
    pub const fn truthy(self) -> bool {
        self.0 & !NIL_BITS != 0
    }
    #[inline(always)]
    pub const fn is_nil(self) -> bool {
        self.0 == NIL_BITS
    }
    #[inline(always)]
    pub const fn is_undef(self) -> bool {
        self.0 == UNDEF_BITS
    }

    // ---- fixnum -----------------------------------------------------------
    #[inline(always)]
    pub const fn is_fixnum(self) -> bool {
        self.0 & FIXNUM_FLAG != 0
    }
    #[inline(always)]
    pub const fn fixable(i: i64) -> bool {
        i >= FIXNUM_MIN && i <= FIXNUM_MAX
    }
    /// Caller guarantees `fixable(i)`.
    #[inline(always)]
    pub const fn fixnum(i: i64) -> Value {
        Value(((i as u64) << 1) | FIXNUM_FLAG)
    }
    #[inline(always)]
    pub const fn as_fixnum(self) -> i64 {
        (self.0 as i64) >> 1
    }

    // ---- flonum -----------------------------------------------------------
    #[inline(always)]
    pub const fn is_flonum(self) -> bool {
        self.0 & FLONUM_MASK == FLONUM_FLAG
    }
    /// `Some` when the double fits the unboxed encoding (the common exponent
    /// range and +0.0); `None` means it needs a heap `Float`.
    #[inline(always)]
    pub fn flonum(d: f64) -> Option<Value> {
        let bits = d.to_bits();
        let top = (bits >> 60) & 0x7;
        if bits != 0x3000_0000_0000_0000 && (top.wrapping_sub(3) & !1) == 0 {
            Some(Value((bits.rotate_left(3) & !1) | FLONUM_FLAG))
        } else if bits == 0 {
            Some(Value(FLONUM_ZERO))
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn as_flonum(self) -> f64 {
        if self.0 == FLONUM_ZERO {
            return 0.0;
        }
        let b63 = self.0 >> 63;
        let t = (2 - b63) | (self.0 & !FLONUM_MASK);
        f64::from_bits(t.rotate_right(3))
    }

    // ---- symbol -----------------------------------------------------------
    #[inline(always)]
    pub const fn is_static_sym(self) -> bool {
        self.0 & SYMBOL_MASK == SYMBOL_FLAG
    }
    #[inline(always)]
    pub const fn static_sym(id: u64) -> Value {
        Value((id << SYMBOL_SHIFT) | SYMBOL_FLAG)
    }
    #[inline(always)]
    pub const fn sym_id(self) -> u64 {
        self.0 >> SYMBOL_SHIFT
    }

    // ---- heap -------------------------------------------------------------
    #[inline(always)]
    pub const fn is_immediate(self) -> bool {
        self.0 & IMMEDIATE_MASK != 0 || self.0 == 0
    }
    #[inline(always)]
    pub const fn is_heap(self) -> bool {
        !self.is_immediate()
    }
    #[inline(always)]
    pub fn from_ptr(p: *mut Header) -> Value {
        Value(p as u64)
    }
    #[inline(always)]
    pub fn as_ptr(self) -> *mut Header {
        self.0 as *mut Header
    }
}

/// The default Value is `nil`.
impl Default for Value {
    #[inline(always)]
    fn default() -> Value {
        Value::NIL
    }
}

impl core::fmt::Debug for Value {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            FALSE_BITS => f.write_str("false"),
            NIL_BITS => f.write_str("nil"),
            TRUE_BITS => f.write_str("true"),
            UNDEF_BITS => f.write_str("undef"),
            _ if self.is_fixnum() => write!(f, "{}", self.as_fixnum()),
            _ if self.is_flonum() => write!(f, "{:?}", self.as_flonum()),
            _ if self.is_static_sym() => write!(f, "sym#{}", self.sym_id()),
            _ => write!(f, "obj@{:#x}", self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixnum_roundtrip() {
        for i in [0, 1, -1, 42, FIXNUM_MAX, FIXNUM_MIN] {
            let v = Value::fixnum(i);
            assert!(v.is_fixnum() && !v.is_heap());
            assert_eq!(v.as_fixnum(), i);
        }
        assert!(!Value::fixable(FIXNUM_MAX + 1));
    }

    #[test]
    fn flonum_roundtrip() {
        for d in [0.0, 1.0, -1.0, 3.14159, 1e50, -1e-50, 2.5e-77, 1e77] {
            let v = Value::flonum(d).expect("in range");
            assert!(v.is_flonum() && !v.is_fixnum() && !v.is_heap());
            assert_eq!(v.as_flonum().to_bits(), d.to_bits());
        }
        for d in [f64::NAN, f64::INFINITY, 1e300, 1e-300, 1e100, -0.0] {
            assert!(Value::flonum(d).is_none());
        }
    }

    #[test]
    fn specials() {
        assert!(!Value::NIL.truthy() && !Value::FALSE.truthy());
        assert!(Value::TRUE.truthy() && Value::fixnum(0).truthy());
        assert!(Value::NIL.is_immediate() && Value::FALSE.is_immediate());
        let s = Value::static_sym(77);
        assert!(s.is_static_sym() && !s.is_fixnum() && !s.is_flonum());
        assert_eq!(s.sym_id(), 77);
    }
}
