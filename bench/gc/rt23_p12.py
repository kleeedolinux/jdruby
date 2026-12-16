# rt23 patch 12: concurrent markers read a buffer's slots only after a
# fence, and never those of a fresh buffer.
# (1) A trace hook marks a buffer (visit_derived) and then reads its slots in
# the same trace: a mutator store into the buffer just before the mark may
# still sit in its store buffer (its barrier saw the buffer unmarked: no
# card), so the slots are read only after the next fence: slices outside
# the traced object become ranges of the next round.
# (2) A fresh buffer (allocated during marking) is not marked by markers, so
# the barrier records no store into it until a pause marks it: the owner is
# traced by a pause instead.
C = "crates/jdruby-gc/src/collect.rs"
EDITS = [
(C, """    /// concurrent marker: fresh objects it reached (marked by a pause)
    fresh: Vec<*mut Header>,
}""", """    /// concurrent marker: fresh objects it reached (marked by a pause)
    fresh: Vec<*mut Header>,
    /// concurrent marker: slices of other objects (buffers) found in this
    /// round, scanned after the next fence (`conc_mark`)
    ranges_fresh: Vec<(usize, usize)>,
}"""),
(C, """            fresh: Vec::new(),""", """            fresh: Vec::new(),
            ranges_fresh: Vec::new(),"""),
# visit_slice
(C, """        let n = if self.conc {
            match self.conc_clamp(p as usize, n) {
                Some(n) => n,
                None => return,
            }
        } else {
            n
        };
        if self.split && n > 2048 {""", """        let n = if self.conc {
            match self.conc_clamp(p as usize, n) {
                Some((n, false)) => n,
                Some((n, true)) => {
                    // another object's slots (a buffer): after the next fence
                    if n != 0 {
                        self.ranges_fresh.push((p as usize, n | 1 << RANGE_STRIDE_SHIFT));
                    }
                    self.work += 16;
                    return;
                }
                None => return,
            }
        } else {
            n
        };
        if self.split && n > 2048 {"""),
# visit_pairs
(C, """        let n = if self.conc {
            match self.conc_clamp(p as usize, n * stride) {
                Some(w) => w / stride.max(1),
                None => return,
            }
        } else {
            n
        };
        let words = n * stride;""", """        let n = if self.conc {
            match self.conc_clamp(p as usize, n * stride) {
                Some((w, false)) => w / stride.max(1),
                Some((w, true)) => {
                    let w = w / stride.max(1) * stride;
                    if w != 0 {
                        self.ranges_fresh.push((p as usize, w | stride << RANGE_STRIDE_SHIFT));
                    }
                    self.work += 16;
                    return;
                }
                None => return,
            }
        } else {
            n
        };
        let words = n * stride;"""),
# conc_clamp: (words, outside cur) and fresh holders
(C, """    unsafe fn conc_clamp(&mut self, a: usize, n: usize) -> Option<usize> {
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
    }""", """    /// Also returns whether the words lie outside the object being traced
    /// (a buffer). A buffer allocated during marking (fresh): None, the
    /// object being traced is left to a pause (markers do not mark fresh
    /// objects, so no barrier records stores into it before a pause does).
    unsafe fn conc_clamp(&mut self, a: usize, n: usize) -> Option<(usize, bool)> {
        if n == 0 {
            return Some((0, false));
        }
        let Some(o) = (*self.idx).find(a, true) else {
            if !self.cur.is_null() {
                self.deferred.push(self.cur);
            }
            return None;
        };
        let large = (*o).flags & GC_LARGE != 0;
        let fresh = if large {
            crate::conc::is_fresh_large(o as usize)
        } else {
            let b = block_of(o as usize);
            *line_marks(b).add((o as usize - b) / LINE_SIZE) == crate::heap::LM_FRESH
        };
        if fresh && o != self.cur {
            if !self.cur.is_null() {
                self.deferred.push(self.cur);
            }
            return None;
        }
        let end = if large {
            o as usize + (*self.idx).large.get(&(o as usize)).copied().unwrap_or(0)
        } else {
            let b = block_of(o as usize);
            (b + (find_end(b, granule(o as usize)) + 1) * GRANULE).min(b + BLOCK_SIZE)
        };
        Some((n.min(end.saturating_sub(a) / 8), o != self.cur))
    }"""),
# conc_mark: ranges found in a round wait for the fence
(C, """        if v.stack.is_empty() {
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
    let ranges = core::mem::take(&mut v.ranges);""", """        if v.stack.is_empty() {
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            if !v.ranges.is_empty() {
                let mut b = Budget { deadline: None, work: 4096, tick: 0 };
                v.scan_range(&mut b);
                continue;
            }
            if v.ranges_fresh.is_empty() {
                break;
            }
        }
        if st {
            stress_point(rng);
        }
        // objects marked and buffer slices found since the last fence
        fence();
        core::mem::swap(&mut ready, &mut v.stack);
        v.ranges.append(&mut v.ranges_fresh);
    }
    v.cur = core::ptr::null_mut();
    if !v.stack.is_empty() || !v.ranges_fresh.is_empty() {
        // handed back as ready: fence them first
        fence();
    }
    let mut rest: Vec<usize> = ready.into_iter().map(|p| p as usize).collect();
    rest.extend(v.stack.drain(..).map(|p| p as usize));
    let mut ranges = core::mem::take(&mut v.ranges);
    ranges.append(&mut v.ranges_fresh);"""),
]
