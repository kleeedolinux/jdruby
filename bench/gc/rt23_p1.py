# rt23 patch 1: concurrent old-generation marking (ADR 0004), JDRUBY_GC_CONCURRENT=1.
C = "crates/jdruby-gc/src/collect.rs"
L = "crates/jdruby-gc/src/lib.rs"
EDITS = [
# ---- lib.rs ---------------------------------------------------------------
(L, """mod collect;
mod heap;""", """mod collect;
mod conc;
mod heap;"""),
(L, """        unsafe { (*v.as_ptr()).flags |= GC_NOMOVE };""",
"""        // atomic: a concurrent marker may be setting GC_MARK (conc.rs)
        unsafe { core::sync::atomic::AtomicU64::from_ptr(&mut (*v.as_ptr()).flags).fetch_or(GC_NOMOVE, Ordering::AcqRel) };"""),
(L, """    (*obj).flags |= jdruby_abi::FL_FINALIZE;
    if (*obj).flags & GC_LARGE == 0 {""", """    core::sync::atomic::AtomicU64::from_ptr(&mut (*obj).flags).fetch_or(jdruby_abi::FL_FINALIZE, Ordering::AcqRel);
    if (*obj).flags & GC_LARGE == 0 {"""),
(L, """    (*new).flags = ((*new).flags | GC_MARK) & !GC_AGING;""",
"""    let nf = core::sync::atomic::AtomicU64::from_ptr(&mut (*new).flags);
    nf.fetch_or(GC_MARK, Ordering::AcqRel);
    nf.fetch_and(!GC_AGING, Ordering::AcqRel);"""),
(L, """/// Every stop-the-world pause so far: (kind index into `PAUSE_NAMES`, ns).""",
"""/// Concurrent marking (`JDRUBY_GC_CONCURRENT=1`): may marker threads trace
/// objects of `kind` while mutators run? Only kinds whose trace hook reads
/// nothing but the object and its GC-heap buffers qualify (defaults: Object,
/// String, Array, Hash, Float, Bignum, Range, Proc, Env, Exception,
/// Internal); the others are traced in pauses.
pub fn set_kind_concurrent(kind: u8, ok: bool) {
    collect::set_kind_concurrent(kind, ok);
}

/// Concurrent marking counters: (marker ns, objects traced by markers,
/// fences, handovers, cycles finished with markers, objects deferred).
pub fn conc_stats() -> [u64; 6] {
    use conc::*;
    [&MARK_NS, &MARKED, &FENCES, &HANDOVERS, &CYCLES, &DEFERRED].map(|a| a.load(Ordering::Relaxed))
}

/// Every stop-the-world pause so far: (kind index into `PAUSE_NAMES`, ns)."""),
# ---- collect.rs: Visitor fields ----------------------------------------------
(C, """    escapes: Vec<(usize, usize)>,
}

/// Root-list entries""", """    escapes: Vec<(usize, usize)>,
    /// concurrent marker (`conc_mark`, conc.rs): references are checked to
    /// be object starts, slices are clamped to their object, marks are
    /// atomic and go to `stack` ("fresh", traced after the next fence)
    conc: bool,
    /// concurrent marker: grey objects left to a pause
    deferred: Vec<*mut Header>,
}

/// Root-list entries"""),
(C, """            escapes: Vec::new(),
            stack,
            idx,""", """            escapes: Vec::new(),
            conc: false,
            deferred: Vec::new(),
            stack,
            idx,"""),
# visit_inner
(C, """            unsafe {
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() && (*v.as_ptr()).flags & crate::FL_STACK == 0 {
                    self.bad_ref(v);
                }
                let p = v.as_ptr();
                self.mark(p);""", """            unsafe {
                if self.conc {
                    // a racy read may see any word: exact object starts only
                    if (*self.idx).find(v.0 as usize, false).is_some() {
                        self.mark_conc(v.as_ptr());
                    }
                    return;
                }
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() && (*v.as_ptr()).flags & crate::FL_STACK == 0 {
                    self.bad_ref(v);
                }
                let p = v.as_ptr();
                self.mark(p);"""),
# visit_slice / visit_pairs clamp
(C, """    pub unsafe fn visit_slice(&mut self, p: *mut Value, n: usize) {
        if self.split && n > 2048 {""", """    pub unsafe fn visit_slice(&mut self, p: *mut Value, n: usize) {
        let n = if self.conc {
            match self.conc_clamp(p as usize, n) {
                Some(n) => n,
                None => return,
            }
        } else {
            n
        };
        if self.split && n > 2048 {"""),
(C, """    pub unsafe fn visit_pairs(&mut self, p: *mut Value, n: usize, stride: usize) {
        let words = n * stride;""", """    pub unsafe fn visit_pairs(&mut self, p: *mut Value, n: usize, stride: usize) {
        let n = if self.conc {
            match self.conc_clamp(p as usize, n * stride) {
                Some(w) => w / stride.max(1),
                None => return,
            }
        } else {
            n
        };
        let words = n * stride;"""),
# mark: conc path
(C, """    #[inline(always)]
    unsafe fn mark(&mut self, p: *mut Header) {
        if (*p).flags & crate::FL_STACK != 0 {""", """    #[inline(always)]
    unsafe fn mark(&mut self, p: *mut Header) {
        if self.conc {
            return self.mark_conc(p);
        }
        if (*p).flags & crate::FL_STACK != 0 {"""),
(C, """    /// Trace grey objects until the stack is empty (true) or the budget is
    /// exhausted (false).""", """    /// Concurrent marker: mark `p` (an exact object start) with atomic
    /// writes only (conc.rs); newly marked objects go to `stack`.
    #[inline]
    unsafe fn mark_conc(&mut self, p: *mut Header) {
        let f = core::ptr::read_volatile(&(*p).flags);
        if f & (GC_MARK | crate::FL_STACK) != 0 {
            return;
        }
        if f & GC_LARGE == 0 {
            // bitmap first: a header mark always has its bitmap bit
            let (b, g) = (block_of(p as usize), granule(p as usize));
            let w = core::sync::atomic::AtomicU64::from_ptr((b + OFF_MARK_BM + (g >> 6) * 8) as *mut u64);
            w.fetch_or(1u64 << (g & 63), Ordering::AcqRel);
        }
        // byte 1 of the header holds the GC bits (GC_MARK = bit 0 of it)
        const M: u8 = (GC_MARK >> 8) as u8;
        let gb = core::sync::atomic::AtomicU8::from_ptr((p as *mut u8).add(1));
        if gb.fetch_or(M, Ordering::AcqRel) & M != 0 {
            return;
        }
        self.stack.push(p);
    }
    /// Concurrent marker: `n` words at `a` that a trace hook is about to
    /// visit (read from an object a mutator may be changing: a new length
    /// with an old buffer): clamp them to the object holding `a`. None: `a`
    /// lies in no heap object; the object being traced is left to a pause.
    unsafe fn conc_clamp(&mut self, a: usize, n: usize) -> Option<usize> {
        if n == 0 {
            return Some(0);
        }
        let Some(o) = (*self.idx).find(a, true) else {
            if !self.cur.is_null() {
                self.deferred.push(self.cur);
            }
            return None;
        };
        let end = if (*o).flags & GC_LARGE != 0 {
            o as usize + (*self.idx).large.get(&(o as usize)).copied().unwrap_or(0)
        } else {
            let b = block_of(o as usize);
            (b + (find_end(b, granule(o as usize)) + 1) * GRANULE).min(b + BLOCK_SIZE)
        };
        Some(n.min(end.saturating_sub(a) / 8))
    }
    /// Trace grey objects until the stack is empty (true) or the budget is
    /// exhausted (false)."""),
# ---- concurrent marker body, remembered-set queueing, pause filter --------
(C, """/// Start a full cycle (world stopped by the caller's pause).
unsafe fn cycle_begin(h: &mut Heap) {""", """/// Kinds a concurrent marker may trace (`set_kind_concurrent`): bit k of
/// word k / 64. Default: Object 1, String 5, Array 7, Hash 8, Float 9,
/// Bignum 10, Range 11, Proc 12, Env 13, Exception 16, Internal 23.
static CONC_KINDS: [AtomicU64; 4] = [
    AtomicU64::new((1 << 1) | (1 << 5) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 16) | (1 << 23)),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
pub(crate) fn set_kind_concurrent(kind: u8, ok: bool) {
    let (w, b) = ((kind >> 6) as usize, 1u64 << (kind & 63));
    if ok {
        CONC_KINDS[w].fetch_or(b, Ordering::Relaxed);
    } else {
        CONC_KINDS[w].fetch_and(!b, Ordering::Relaxed);
    }
}
/// A concurrent marker may trace `p` (not a frame object, kind listed).
#[inline]
pub(crate) unsafe fn conc_safe(p: *mut Header) -> bool {
    let f = core::ptr::read_volatile(&(*p).flags);
    let k = (f & 0xff) as usize;
    f & crate::FL_STACK == 0 && CONC_KINDS[k >> 6].load(Ordering::Relaxed) & (1u64 << (k & 63)) != 0
}

/// Concurrent marker body (conc.rs `marker_loop`): trace `stack` (ready:
/// handed over by a pause, which was a handshake) and `ranges` until the
/// work is done or `conc::STOP`. Objects this marker marks wait in
/// `v.stack` until the next process-wide fence (conc.rs, "store/mark
/// ordering"). Returns the unfinished grey objects and ranges, the grey
/// objects only a pause may trace, and the number traced.
pub(crate) unsafe fn conc_mark(stack: Vec<usize>, ranges: Vec<(usize, usize)>, rng: &mut u64) -> (Vec<usize>, Vec<(usize, usize)>, Vec<usize>, u64) {
    use crate::conc::{fence, stress, stress_point, STOP};
    let mut guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*guard, false, Vec::new());
    v.split = true;
    v.conc = true;
    v.ranges = ranges;
    let st = stress();
    let mut ready: Vec<*mut Header> = stack.into_iter().map(|a| a as *mut Header).collect();
    let mut n = 0u64;
    let mut tick = 0u32;
    'out: loop {
        while let Some(p) = ready.pop() {
            if !conc_safe(p) {
                v.deferred.push(p);
                continue;
            }
            v.cur = p;
            trace_obj(p, &mut v);
            v.cur = core::ptr::null_mut();
            v.work = 0;
            n += 1;
            tick += 1;
            if tick & 63 == 0 {
                if st {
                    stress_point(rng);
                }
                if STOP.load(Ordering::Relaxed) {
                    break 'out;
                }
                if tick >= 2048 {
                    // let index writers (large allocations, new chunks) in
                    tick = 0;
                    drop(guard);
                    guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
                    v.idx = &*guard;
                }
            }
        }
        if v.stack.is_empty() {
            if v.ranges.is_empty() || STOP.load(Ordering::Relaxed) {
                break;
            }
            let mut b = Budget { deadline: None, work: 4096, tick: 0 };
            v.scan_range(&mut b);
            continue;
        }
        if st {
            stress_point(rng);
        }
        fence();
        core::mem::swap(&mut ready, &mut v.stack);
    }
    v.cur = core::ptr::null_mut();
    if !v.stack.is_empty() {
        // handed back as ready: fence them first
        fence();
    }
    let mut rest: Vec<usize> = ready.into_iter().map(|p| p as usize).collect();
    rest.extend(v.stack.drain(..).map(|p| p as usize));
    let ranges = core::mem::take(&mut v.ranges);
    let deferred: Vec<usize> = v.deferred.drain(..).map(|p| p as usize).collect();
    drop(v);
    drop(guard);
    (rest, ranges, deferred, n)
}

/// Concurrent cycles: queue remembered objects for the markers instead of
/// retracing them in the pause (dirty cards become ranges, as in a slice).
unsafe fn retrace_push(v: &mut Visitor, remset: &[usize]) {
    for &e in remset {
        PAUSE_REMSET.fetch_add(1, Ordering::Relaxed);
        if e & 1 == 0 {
            let p = e as *mut Header;
            (*p).flags &= !GC_REM;
            v.stack.push(p);
        } else {
            scan_cards(v, e & !1);
        }
    }
    v.work = 0;
}

/// Concurrent cycles, in a pause: trace the grey objects markers may not
/// (`conc_safe`) until only safe ones are left or the budget is spent
/// (frame objects always: their frame may be gone by the next pause).
/// Returns the unsafe ones left for a later pause.
unsafe fn stw_filter(v: &mut Visitor, b: &mut Budget, marked: &mut u64) -> Vec<usize> {
    let mut keep = Vec::with_capacity(v.stack.len());
    let mut left = Vec::new();
    let mut out = false;
    while let Some(p) = v.stack.pop() {
        if conc_safe(p) {
            keep.push(p);
            continue;
        }
        if out && (*p).flags & crate::FL_STACK == 0 {
            left.push(p as usize);
            continue;
        }
        *marked += 1;
        v.cur = p;
        trace_obj(p, v);
        v.cur = core::ptr::null_mut();
        let w = core::mem::take(&mut v.work);
        out |= b.spend(1 + w / 8);
    }
    v.stack = keep;
    left
}

/// Start a full cycle (world stopped by the caller's pause).
unsafe fn cycle_begin(h: &mut Heap) {"""),
# ---- cycle_step: end of clearing -> hand over --------------------------------
(C, """        h.pinned.append(&mut v.pinned);
        h.evac_slots.append(&mut v.slots);
        h.evac_nh.append(&mut v.nh);
        h.cycle = Cycle::Marking { stack: core::mem::take(&mut v.stack), ranges: core::mem::take(&mut v.ranges), attempts: 0, roots_pending };
        return false;""", """        h.pinned.append(&mut v.pinned);
        h.evac_slots.append(&mut v.slots);
        h.evac_nh.append(&mut v.nh);
        if crate::conc::on() {
            // concurrent marking: the markers take the grey objects now
            let mut m = 0u64;
            let left = stw_filter(&mut v, &mut Budget::new(h.cfg.slice_ns, usize::MAX), &mut m);
            h.stats.last_marked += m;
            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            crate::conc::give(st, core::mem::take(&mut v.ranges), left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: 0, roots_pending };
            return false;
        }
        h.cycle = Cycle::Marking { stack: core::mem::take(&mut v.stack), ranges: core::mem::take(&mut v.ranges), attempts: 0, roots_pending };
        return false;"""),
# ---- cycle_step: marking slice ---------------------------------------------
(C, """    let (stack, ranges, attempts, mut roots_pending) = match core::mem::replace(&mut h.cycle, Cycle::Idle) {
        Cycle::Marking { stack, ranges, attempts, roots_pending } => (stack, ranges, attempts, roots_pending),
        _ => return true,
    };
    *pz_kind = P_SLICE;
    let idx_guard = INDEX.read().unwrap_or_else(|e| e.into_inner());""", """    let (mut stack, mut ranges, attempts, mut roots_pending) = match core::mem::replace(&mut h.cycle, Cycle::Idle) {
        Cycle::Marking { stack, ranges, attempts, roots_pending } => (stack, ranges, attempts, roots_pending),
        _ => return true,
    };
    *pz_kind = P_SLICE;
    // Concurrent marking (conc.rs): take the markers' work back. This slice
    // then traces in the pause only what markers may not (`stw_filter`)
    // and tries termination when nothing is grey, unless it assists a
    // runaway mutator or must finish (unbounded budget): those drain here.
    let (cs, cr, cstw, cm) = crate::conc::take();
    stack.extend(cs.into_iter().map(|a| a as *mut Header));
    stack.extend(cstw.into_iter().map(|a| a as *mut Header));
    ranges.extend(cr);
    h.stats.last_marked += cm;
    let conc = crate::conc::on() && !crate::conc::ASSIST.swap(false, Ordering::Relaxed) && !(b.deadline.is_none() && b.work == usize::MAX);
    let idx_guard = INDEX.read().unwrap_or_else(|e| e.into_inner());"""),
(C, """    let remset = timed(h, PH_REMSET, |h| take_remsets(h, tg, false));
    timed(h, PH_REMSET, |_| retrace(&mut v, &remset));
    v.epoch = full_epoch(h);
    v.root_quota = root_quota_for(h, b);
    if roots_pending {
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        roots_pending = core::mem::take(&mut v.roots_incomplete);
    }
    let mut done = timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;""", """    let remset = timed(h, PH_REMSET, |h| take_remsets(h, tg, false));
    if conc {
        timed(h, PH_REMSET, |_| retrace_push(&mut v, &remset));
    } else {
        timed(h, PH_REMSET, |_| retrace(&mut v, &remset));
    }
    v.epoch = full_epoch(h);
    v.root_quota = root_quota_for(h, b);
    if roots_pending {
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        roots_pending = core::mem::take(&mut v.roots_incomplete);
    }
    // (concurrent: the markers are out of work, so what is grey now is the
    // barrier's delta since the last slice: drained here within the budget,
    // the rest goes back to the markers below)
    let mut done = timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;"""),
(C, """    if !done {
        let (st, rg) = (core::mem::take(&mut v.stack), core::mem::take(&mut v.ranges));
        drop(v);
        h.cycle = Cycle::Marking { stack: st, ranges: rg, attempts: attempts + u32::from(tried_term), roots_pending };
        return false;
    }
    drop(v);
    drop(idx_guard);
    *pz_kind = P_TERM;
    cycle_finish(h, tg);
    true""", """    if !done {
        if conc {
            // grey objects markers may not trace: some now, the rest later
            let mut m = 0u64;
            let left = stw_filter(&mut v, &mut Budget::new(50_000, usize::MAX), &mut m);
            h.stats.last_marked += m;
            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            let rg = core::mem::take(&mut v.ranges);
            drop(v);
            crate::conc::give(st, rg, left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: attempts + u32::from(tried_term), roots_pending };
            return false;
        }
        let (st, rg) = (core::mem::take(&mut v.stack), core::mem::take(&mut v.ranges));
        drop(v);
        h.cycle = Cycle::Marking { stack: st, ranges: rg, attempts: attempts + u32::from(tried_term), roots_pending };
        return false;
    }
    drop(v);
    drop(idx_guard);
    *pz_kind = P_TERM;
    crate::conc::finish(conc);
    cycle_finish(h, tg);
    true"""),
# no evacuation with concurrent markers (candidates are bitmap-only marks)
(C, """    let budget = if h.evac_stw { h.cfg.evac_sync_bytes } else { h.cfg.evac_bytes };
    if budget == 0 || h.cfg.evac_pct == 0 {
        return;
    }""", """    let budget = if h.evac_stw { h.cfg.evac_sync_bytes } else { h.cfg.evac_bytes };
    if budget == 0 || h.cfg.evac_pct == 0 || crate::conc::on() {
        return;
    }"""),
# ---- on_slow_path: no mutator slices while the markers have work -----------
(C, """        _ => {
            if h.young_alloc < h.next_slice {
                return;
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            // assist ramp""", """        _ => {
            // concurrent marking: markers out of work = slice now (it drains
            // the barrier's delta and attempts termination)
            let conc_idle = crate::conc::on() && !crate::conc::working();
            if h.young_alloc < h.next_slice && !conc_idle {
                return;
            }
            if crate::conc::on() {
                // otherwise a slice only when the mutator runs away from
                // the markers (it then drains in mutator time, as before)
                let during = h.young_alloc - h.cycle_start_alloc;
                let quarter = (h.full_threshold / 4).max(h.young_limit).max(1);
                let run = runaway_bytes(during, h.young_large_alloc - h.cycle_start_large);
                let runaway = run > 8 * quarter;
                if !runaway && crate::conc::working() {
                    return;
                }
                crate::conc::ASSIST.store(runaway, Ordering::Relaxed);
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            // assist ramp"""),
]
