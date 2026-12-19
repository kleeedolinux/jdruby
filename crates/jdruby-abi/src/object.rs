//! Heap object header. Every heap object starts with these 16 bytes.

use crate::value::Value;

#[repr(C)]
pub struct Header {
    /// bits 0..8   `Kind`
    /// bits 8..16  owned by JDGC (mark / old / pinned / remembered / ...)
    /// bits 16..32 flags common to all kinds (`FL_*`)
    /// bits 32..64 kind-specific
    pub flags: u64,
    pub class: Value,
}

pub const KIND_MASK: u64 = 0xff;
pub const GC_BITS_SHIFT: u32 = 8;
pub const GC_BITS_MASK: u64 = 0xff << GC_BITS_SHIFT;

pub const FL_FROZEN: u64 = 1 << 16;
/// Has a singleton class installed in `class`.
pub const FL_SINGLETON: u64 = 1 << 17;
/// Has instance variables stored out of line (generic ivar table).
pub const FL_EXIVAR: u64 = 1 << 18;
/// Has a finalizer registered (`ObjectSpace.define_finalizer` / native free).
pub const FL_FINALIZE: u64 = 1 << 19;
/// yj4: a frame-allocated object (stack Proc): never a heap object; the GC
/// must not mark, trace, move or remember it (its fields are covered by the
/// conservative scan of the stack it lives on).
pub const FL_STACK: u64 = 1 << 23;
/// Bits 24..25 belong to JDGC (young-generation age, `jdruby_gc::GC_AGE_MASK`;
/// main 25104): runtime code must not use them. Change header flags of a heap
/// object only with `jdruby_gc::fl_set` / `fl_clear` / `set_kind_bits` (they
/// never rewrite the GC byte, bits 8..16, which concurrent markers set).
pub const GC_AGE_BITS: u64 = 3 << 24;
/// Ractor.send(move: true) invalidated this reference. The collector
/// still traces and frees it according to its original layout.
pub const FL_MOVED: u64 = 1 << 29;
pub const FL_KIND_SHIFT: u32 = 32;

/// Built-in layouts. The runtime owns the struct behind each kind; JDGC only
/// needs the kind to pick the trace function.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Free = 0,
    Object = 1,
    Class = 2,
    Module = 3,
    /// Include/prepend proxy in an ancestor chain.
    IClass = 4,
    String = 5,
    Symbol = 6,
    Array = 7,
    Hash = 8,
    Float = 9,
    Bignum = 10,
    Range = 11,
    Proc = 12,
    /// Heap environment holding captured local variables.
    Env = 13,
    Regexp = 14,
    MatchData = 15,
    Exception = 16,
    Method = 17,
    Struct = 18,
    Rational = 19,
    Complex = 20,
    Io = 21,
    /// Opaque native payload with mark/free callbacks (C API `TypedData`).
    Data = 22,
    /// Runtime-internal objects never exposed to Ruby (method entries, crefs,
    /// throw tags, ...).
    Internal = 23,
    Binding = 24,
    Thread = 25,
    Fiber = 26,
    Enumerator = 27,
    Time = 28,
    Set = 29,
}
pub const KIND_COUNT: usize = 30;

impl Header {
    #[inline(always)]
    pub fn kind_bits(&self) -> u8 {
        (self.flags & KIND_MASK) as u8
    }
    #[inline(always)]
    pub fn is_frozen(&self) -> bool {
        self.flags & FL_FROZEN != 0
    }
}

/// Captured-variable environment: `Kind::Env`, laid out so compiled code can
/// index it inline: `slots[i]` is at `ENV_SLOTS_OFFSET + 8 * i`.
#[repr(C)]
pub struct EnvHead {
    pub header: Header,
    /// Environment of the enclosing scope, or `nil`.
    pub parent: Value,
    pub len: u64,
    // followed by `len` Values
}
pub const ENV_PARENT_OFFSET: usize = 16;
pub const ENV_SLOTS_OFFSET: usize = 32;
