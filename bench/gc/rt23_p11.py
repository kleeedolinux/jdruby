# rt23 patch 11 (Task 2a, main 25104: header bits 24..25 are GC-owned age
# bits): promotion after `young_age` + 1 young survivals (JDRUBY_GC_AGE,
# Config::young_age; default 1 = promoted at the 2nd survival, unchanged).
C = "crates/jdruby-gc/src/collect.rs"
L = "crates/jdruby-gc/src/lib.rs"
EDITS = [
(C, """            let age = if self.young && !self.tenure && f & GC_AGED == 0 && self.aging.len() < AGING_CAP_N.load(Ordering::Relaxed) {
                self.aging.push(p);
                GC_AGED | GC_AGING
            } else {
                0
            };
            (*p).flags = f | GC_MARK | age;""", """            // survivals so far: 0 (no GC_AGED), else 1 + the age bits
            // (`GC_AGE_MASK`); promoted once they reach `young_age` + 1
            let s = if f & GC_AGED == 0 { 0 } else { 1 + ((f & GC_AGE_MASK) >> GC_AGE_SHIFT) as u32 };
            let age = if self.young && !self.tenure && s < YOUNG_AGE.load(Ordering::Relaxed) && self.aging.len() < AGING_CAP_N.load(Ordering::Relaxed) {
                self.aging.push(p);
                GC_AGED | GC_AGING | if s == 0 { 0 } else { (s as u64) << GC_AGE_SHIFT }
            } else {
                0
            };
            let f = f & !GC_AGE_MASK;
            (*p).flags = f | GC_MARK | age;"""),
(C, """/// Kinds a concurrent marker may trace (`set_kind_concurrent`): bit k of""", """/// `Config::young_age` (JDRUBY_GC_AGE): young survivals before promotion
/// minus one, 1..=4 (set by `init`).
pub(crate) static YOUNG_AGE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);

/// Kinds a concurrent marker may trace (`set_kind_concurrent`): bit k of"""),
(L, """pub(crate) const GC_AGING: u64 = 1 << 13;""", """pub(crate) const GC_AGING: u64 = 1 << 13;
/// Header bits 24..25: GC-owned age (main 25104; jdruby-abi object.rs):
/// young survivals beyond the first, for `Config::young_age` > 1. Written
/// only in young pauses; mutator flag updates (`fl_set`, bytes 2..3) keep
/// them.
pub const GC_AGE_SHIFT: u32 = 24;
pub const GC_AGE_MASK: u64 = 3 << GC_AGE_SHIFT;"""),
(L, """    /// Young collections an object survives before it is promoted: 1 = the
    /// second one that reaches it promotes it (`GC_AGED`). Only 1 is
    /// implemented (the age-2 mode was removed: no measured benefit); the
    /// field and `JDRUBY_GC_AGE` (vm.rs) are kept and ignored.
    pub young_age: u32,""", """    /// Young collections an object survives before it is promoted, minus
    /// one: 1 = the second one that reaches it promotes it (`GC_AGED`);
    /// 2..=4 count further survivals in the age bits (`GC_AGE_MASK`, rt23).
    /// `JDRUBY_GC_AGE` (vm.rs).
    pub young_age: u32,"""),
(L, """    h.cfg = cfg;
    // adaptive tenuring restarts from aging (a new configuration)""", """    collect::YOUNG_AGE.store(cfg.young_age.clamp(1, 4), Ordering::Relaxed);
    h.cfg = cfg;
    // adaptive tenuring restarts from aging (a new configuration)"""),
]
