# rt23 patch 7: markers never mark or trace objects allocated during
# concurrent marking ("fresh": conc.rs FRESH); a pause marks them.
C = "crates/jdruby-gc/src/collect.rs"
H = "crates/jdruby-gc/src/heap.rs"
EDITS = [
# ---- Visitor: fresh list ----------------------------------------------------
(C, """    /// concurrent marker: grey objects left to a pause
    deferred: Vec<*mut Header>,
}""", """    /// concurrent marker: grey objects left to a pause
    deferred: Vec<*mut Header>,
    /// concurrent marker: fresh objects it reached (marked by a pause)
    fresh: Vec<*mut Header>,
}"""),
(C, """            conc: false,
            deferred: Vec::new(),""", """            conc: false,
            deferred: Vec::new(),
            fresh: Vec::new(),"""),
(C, """        if f & (GC_MARK | crate::FL_STACK) != 0 {
            return;
        }
        if f & GC_LARGE == 0 {
            // bitmap first: a header mark always has its bitmap bit""", """        if f & (GC_MARK | crate::FL_STACK) != 0 {
            return;
        }
        // allocated since marking started: possibly uninitialised, possibly
        // reached through a stale word: a pause marks it (conc.rs FRESH)
        let fresh = if f & GC_LARGE == 0 {
            let b = block_of(p as usize);
            let lm = *line_marks(b).add((p as usize - b) / LINE_SIZE);
            CONC_LM[(lm as usize).min(3)].fetch_add(1, Ordering::Relaxed);
            lm == crate::heap::LM_FRESH
        } else {
            crate::conc::is_fresh_large(p as usize)
        };
        if fresh {
            self.fresh.push(p);
            return;
        }
        if f & GC_LARGE == 0 {
            // bitmap first: a header mark always has its bitmap bit"""),
# conc_mark returns the fresh list
(C, """pub(crate) unsafe fn conc_mark(stack: Vec<usize>, ranges: Vec<(usize, usize)>, rng: &mut u64) -> (Vec<usize>, Vec<(usize, usize)>, Vec<usize>, u64) {""",
 """pub(crate) unsafe fn conc_mark(stack: Vec<usize>, ranges: Vec<(usize, usize)>, rng: &mut u64) -> (Vec<usize>, Vec<(usize, usize)>, Vec<usize>, u64, Vec<usize>) {"""),
(C, """    let deferred: Vec<usize> = v.deferred.drain(..).map(|p| p as usize).collect();
    drop(v);
    drop(guard);
    (rest, ranges, deferred, n)
}""", """    let deferred: Vec<usize> = v.deferred.drain(..).map(|p| p as usize).collect();
    let fresh: Vec<usize> = v.fresh.drain(..).map(|p| p as usize).collect();
    drop(v);
    drop(guard);
    (rest, ranges, deferred, n, fresh)
}"""),
# marking start: fresh allocation tagging on, open TLAB regions tagged
(C, """        if crate::conc::on() {
            // concurrent marking: the markers take the grey objects now
            let mut m = 0u64;""", """        if crate::conc::on() {
            // concurrent marking: from now on allocation is fresh (conc.rs
            // FRESH); the rest of every open TLAB region counts as fresh
            crate::conc::FRESH.store(true, Ordering::SeqCst);
            for &r in tg.list.iter() {
                crate::heap::tag_fresh_tlab(&(*r).tlab);
            }
            // the markers take the grey objects now
            let mut m = 0u64;"""),
# slices: fresh objects reached by markers are marked here
(C, """    let (cs, cr, cstw, cm) = crate::conc::take();
    stack.extend(cs.into_iter().map(|a| a as *mut Header));""", """    let (cs, cr, cstw, cm) = crate::conc::take();
    let cfresh = crate::conc::take_fresh();
    stack.extend(cs.into_iter().map(|a| a as *mut Header));"""),
(C, """    v.split = true;
    v.ranges = ranges;
    v.evac = !h.evac_blocks.is_empty();
    v.stw = h.evac_stw;
    if !h.evac_stw {""", """    v.split = true;
    v.ranges = ranges;
    v.evac = !h.evac_blocks.is_empty();
    v.stw = h.evac_stw;
    for a in cfresh {
        // initialised by now (this is a pause): marked and traced as usual
        v.visit_value(Value(a as u64));
    }
    if !h.evac_stw {"""),
(C, """/// Concurrent cycles under `JDRUBY_GC_VERIFY` (main 25069): every block""", """/// Diagnostics: line mark values seen by `mark_conc` (0, 1, fresh, other).
pub(crate) static CONC_LM: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Concurrent cycles under `JDRUBY_GC_VERIFY` (main 25069): every block"""),
(C, """        eprintln!("JDGC verify (concurrent): {} of {n} marked objects lost GC_MARK""", """        eprintln!("JDGC verify (concurrent): mark_conc line marks seen {:?}", CONC_LM.iter().map(|a| a.load(Ordering::Relaxed)).collect::<Vec<_>>());
        eprintln!("JDGC verify (concurrent): {} of {n} marked objects lost GC_MARK"""),
(C, """unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {
    if h.cfg.verify && crate::conc::on() {
        check_header_marks(h);
    }""", """unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {
    if h.cfg.verify && crate::conc::on() {
        check_header_marks(h);
    }
    crate::conc::fresh_end();"""),
# ---- heap.rs: tagging --------------------------------------------------------
(H, """#[cold]
#[inline(never)]
pub unsafe fn alloc_slow(size: usize, flags: u64, class: Value) -> *mut Header {""", """/// Line mark of a line handed to a TLAB during concurrent marking (conc.rs
/// FRESH): nonzero = in use for the allocator, recomputed by the sweep.
pub(crate) const LM_FRESH: u8 = 2;

/// Tag the lines of `[s, e)` fresh (concurrent marking).
pub(crate) unsafe fn tag_fresh(s: usize, e: usize) {
    if e <= s {
        return;
    }
    let b = block_of(s);
    let lm = line_marks(b);
    for l in (s - b) / LINE_SIZE..((e - 1 - b) / LINE_SIZE + 1).min(LINES) {
        *lm.add(l) = LM_FRESH;
    }
}

/// Marking starts: what an open TLAB region still hands out is fresh (the
/// line holding the cursor too: its objects so far are marked by pauses).
pub(crate) unsafe fn tag_fresh_tlab(t: &Tlab) {
    if t.limit != 0 && t.cursor < t.limit {
        tag_fresh(t.cursor, t.limit);
    }
    if t.ov_limit != 0 && t.ov_cursor < t.ov_limit {
        tag_fresh(t.ov_cursor, t.ov_limit);
    }
}

#[cold]
#[inline(never)]
pub unsafe fn alloc_slow(size: usize, flags: u64, class: Value) -> *mut Header {"""),
(H, """        let b = acquire_block(h, true);
        let (s, e) = (b + DATA_START, b + BLOCK_SIZE);
        prepare_hole(s, e);""", """        let b = acquire_block(h, true);
        let (s, e) = (b + DATA_START, b + BLOCK_SIZE);
        prepare_hole(s, e);
        if crate::conc::FRESH.load(Ordering::Relaxed) {
            tag_fresh(s, e);
        }"""),
(H, """        if next_hole(t, size, h.cfg.stress) {
            let p = (*t).cursor;""", """        if next_hole(t, size, h.cfg.stress) {
            if crate::conc::FRESH.load(Ordering::Relaxed) {
                tag_fresh((*t).cursor, (*t).limit);
            }
            let p = (*t).cursor;"""),
(H, """    h.young_large.push(p as usize);
    INDEX.write().unwrap_or_else(|e| e.into_inner()).add_large(p as usize, size);
    p
}""", """    h.young_large.push(p as usize);
    if crate::conc::FRESH.load(Ordering::Relaxed) {
        crate::conc::fresh_large_add(p as usize);
    }
    INDEX.write().unwrap_or_else(|e| e.into_inner()).add_large(p as usize, size);
    p
}"""),
]
