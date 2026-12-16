# rt23 patch 6: concurrent clearing phase; big barrier deltas go to the markers.
C = "crates/jdruby-gc/src/collect.rs"
EDITS = [
(C, """        // Marking starts: remembered objects of before are meaningless now
        // (every REM bit was cleared with the marks).
        let _ = take_remsets(h, tg, false);""", """        // Marking starts: remembered objects of before are meaningless now
        // (every REM bit was cleared with the marks). With concurrent
        // clearing a mutator may have set GC_REM / GC_CREM right after a
        // marker cleared the object (its barrier read the old GC_MARK): the
        // entries are dropped here, so their bits must go too, or the object
        // is never remembered again once it is marked.
        for e in take_remsets(h, tg, false) {
            let p = (e & !1) as *mut Header;
            (*p).flags &= !(if e & 1 == 0 { GC_REM } else { GC_CREM });
        }"""),
(C, """    if let Cycle::Clearing { .. } = h.cycle {
        *pz_kind = P_CLEAR;
        let t = Instant::now();
        let mut finished = false;
        if let Cycle::Clearing { blocks, next, large } = &mut h.cycle {
            for p in large.drain(..) {""", """    if let Cycle::Clearing { .. } = h.cycle {
        *pz_kind = P_CLEAR;
        let t = Instant::now();
        let mut finished = false;
        // Concurrent marking: the markers drop the marks too (`conc_clear`);
        // what they did not finish comes back here (and is done in this
        // pause when it assists a runaway mutator or must finish).
        let cc = crate::conc::on() && crate::conc::clear_on() && !crate::conc::ASSIST.swap(false, Ordering::Relaxed) && !(b.deadline.is_none() && b.work == usize::MAX);
        let (cb, cl) = crate::conc::take_clear();
        if let Cycle::Clearing { blocks, next, large } = &mut h.cycle {
            blocks.extend(cb);
            large.extend(cl);
            if cc && (*next < blocks.len() || !large.is_empty()) {
                let rest: Vec<usize> = blocks.drain(*next..).collect();
                crate::conc::give_clear(rest, core::mem::take(large));
                h.stats.phase_ns[PH_CLEAR] += t.elapsed().as_nanos() as u64;
                return false;
            }
            for p in large.drain(..) {"""),
(C, """/// Concurrent cycles: queue remembered objects for the markers instead of""", """/// Concurrent clearing (conc.rs marker threads): drop the cycle marks of
/// `blocks` and `large` while mutators run. Same effect as the clearing
/// slices (`clear_block`; mutators ran between those too), with atomic
/// writes: the mark bitmap words are swapped to zero, header GC bits
/// cleared with an atomic AND on byte 1 (mutators set `GC_REM`/`GC_CREM`
/// atomically and never write byte 1 otherwise). Returns the part not done
/// when `conc::STOP` was seen.
pub(crate) unsafe fn conc_clear(mut blocks: Vec<usize>, mut large: Vec<usize>) -> (Vec<usize>, Vec<usize>) {
    use crate::conc::STOP;
    use core::sync::atomic::AtomicU8;
    const CLR_SMALL: u8 = !(((GC_MARK | GC_REM) >> 8) as u8);
    const CLR_LARGE: u8 = !(((GC_MARK | GC_REM | GC_CREM) >> 8) as u8);
    while let Some(p) = large.pop() {
        AtomicU8::from_ptr((p as *mut u8).add(1)).fetch_and(CLR_LARGE, Ordering::AcqRel);
        let sz = INDEX.read().unwrap_or_else(|e| e.into_inner()).large.get(&p).copied().unwrap_or(0);
        let n = (sz + (1 << crate::heap::CARD_SHIFT) - 1) >> crate::heap::CARD_SHIFT;
        core::ptr::write_bytes(crate::heap::cards_of(p), 0, n);
        if STOP.load(Ordering::Relaxed) {
            return (blocks, large);
        }
    }
    while let Some(b) = blocks.pop() {
        for wi in 0..(BLOCK_SIZE / GRANULE / 64) {
            let wp = AtomicU64::from_ptr((b + OFF_MARK_BM + wi * 8) as *mut u64);
            if wp.load(Ordering::Relaxed) == 0 {
                continue;
            }
            let mut w = wp.swap(0, Ordering::AcqRel);
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                AtomicU8::from_ptr((b + g * GRANULE + 1) as *mut u8).fetch_and(CLR_SMALL, Ordering::AcqRel);
            }
        }
        if STOP.load(Ordering::Relaxed) {
            return (blocks, large);
        }
    }
    (blocks, large)
}

/// Grey objects + range units above which a concurrent slice hands the
/// barrier's delta to the markers instead of draining it in the pause
/// (`JDRUBY_GC_CONC_DRAIN`, default 2048; at most 8 such handovers per
/// cycle, counted in `CONC_BIG`, then slices drain as usual).
static CONC_BIG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
fn conc_drain_max() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("JDRUBY_GC_CONC_DRAIN").ok().and_then(|s| s.parse().ok()).unwrap_or(2048))
}

/// Concurrent cycles: queue remembered objects for the markers instead of"""),
(C, """    // (concurrent: the markers are out of work, so what is grey now is the
    // barrier's delta since the last slice: drained here within the budget,
    // the rest goes back to the markers below)
    let mut done = timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;""", """    // (concurrent: the markers are out of work, so what is grey now is the
    // barrier's delta since the last slice: a big one goes back to the
    // markers at once, a small one is drained here within the budget and
    // the rest goes back below)
    let big = conc && crate::conc::delta_on() && CONC_BIG.load(Ordering::Relaxed) < 8 && v.stack.len() + 16 * v.ranges.len() > conc_drain_max();
    if big {
        CONC_BIG.fetch_add(1, Ordering::Relaxed);
    }
    let mut done = !big && timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;"""),
(C, """            crate::conc::give(st, rg, left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: attempts + u32::from(tried_term), roots_pending };""", """            crate::conc::give(st, rg, left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: attempts + u32::from(tried_term), roots_pending };"""),
(C, """    h.cycle = Cycle::Clearing { blocks: h.blocks.clone(), next: 0, large };""", """    h.cycle = Cycle::Clearing { blocks: h.blocks.clone(), next: 0, large };
    CONC_BIG.store(0, Ordering::Relaxed);"""),
]
