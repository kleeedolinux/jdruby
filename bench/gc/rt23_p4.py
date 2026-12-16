# rt23 patch 4 (jdruby-gc): header helpers for mutator code (main 25069,
# option A) and the VERIFY check that catches a dropped mark.
C = "crates/jdruby-gc/src/collect.rs"
L = "crates/jdruby-gc/src/lib.rs"
EDITS = [
(L, """/// True iff `v` refers to a frame-allocated object.""", """// Header updates by mutator code (rt23; ADR 0004 "header writes"). A
// concurrent marker sets `GC_MARK` with an atomic OR on byte 1 of the header
// (the GC bits 8..16); a plain read-modify-write of the whole word by a
// mutator (`hdr(v).flags |= FL_FROZEN`) can write back a stale byte 1 and
// drop that mark. These helpers write only bytes 2..4 (`FL_*`, bits 16..32)
// or bytes 4..8 (kind-specific bits 32..64), so they never race with the
// GC byte; they cost the same as the plain update. Use them for every
// header flag change of a heap object (`JDRUBY_GC_VERIFY` checks, in
// concurrent cycles, that no mark was dropped).
const _: () = assert!(cfg!(target_endian = "little"));

/// Set `FL_*` bits (`bits` within 16..32) of heap object `v`.
#[inline(always)]
pub fn fl_set(v: Value, bits: u64) {
    debug_assert!(bits & !0xffff_0000 == 0);
    unsafe {
        let q = (v.as_ptr() as *mut u8).add(2) as *mut u16;
        core::ptr::write_volatile(q, core::ptr::read_volatile(q) | (bits >> 16) as u16);
    }
}
/// Clear `FL_*` bits (`bits` within 16..32) of heap object `v`.
#[inline(always)]
pub fn fl_clear(v: Value, bits: u64) {
    debug_assert!(bits & !0xffff_0000 == 0);
    unsafe {
        let q = (v.as_ptr() as *mut u8).add(2) as *mut u16;
        core::ptr::write_volatile(q, core::ptr::read_volatile(q) & !((bits >> 16) as u16));
    }
}
/// Replace the kind-specific bits 32..64 of heap object `v` by `b`.
#[inline(always)]
pub fn set_kind_bits(v: Value, b: u64) {
    unsafe { core::ptr::write_volatile((v.as_ptr() as *mut u32).add(1), b as u32) };
}

/// True iff `v` refers to a frame-allocated object."""),
(C, """/// Marking is complete (world stopped): weak processing and lazy full sweep.
unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {""", """/// Concurrent cycles under `JDRUBY_GC_VERIFY` (main 25069): every block
/// object marked in the bitmap must carry `GC_MARK` in its header (pauses
/// and markers set both, bitmap first; evacuation, which marks candidates
/// in the bitmap only, is off with markers). A header without it lost the
/// mark to a plain read-modify-write of its flags by mutator code during
/// concurrent marking (use `fl_set` / `fl_clear` / `set_kind_bits`).
unsafe fn check_header_marks(h: &Heap) {
    let mut bad: Vec<usize> = Vec::new();
    let mut n = 0usize;
    for &b in h.blocks.iter() {
        for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
            let s = *((b + OFF_START_BM + wi * 8) as *const u64);
            let m = *((b + OFF_MARK_BM + wi * 8) as *const u64);
            let mut w = s & m;
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                let p = (b + g * GRANULE) as *mut Header;
                n += 1;
                if (*p).flags & GC_MARK == 0 && !is_fwd(p) && bad.len() < 20 {
                    bad.push(p as usize);
                }
            }
        }
    }
    if !bad.is_empty() {
        eprintln!("JDGC verify (concurrent): {} of {n} marked objects lost GC_MARK in their header (a non-atomic header write during concurrent marking; use jdruby_gc::fl_set/fl_clear/set_kind_bits)", bad.len());
        for &p in bad.iter() {
            let b = block_of(p);
            eprintln!(
                "  {p:#x} flags={:#x} line_mark={} block_young={} = {}",
                (*(p as *const Header)).flags,
                *line_marks(b).add((p - b) / LINE_SIZE),
                *young(b),
                describe_obj(p as u64)
            );
        }
        std::process::abort();
    }
}

/// Marking is complete (world stopped): weak processing and lazy full sweep.
unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {
    if h.cfg.verify && crate::conc::on() {
        check_header_marks(h);
    }"""),
]
