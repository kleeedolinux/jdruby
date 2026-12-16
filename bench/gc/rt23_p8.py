# rt23 patch 8 (debug, JDRUBY_GC_CONC_CHECK=1): header/bitmap mark consistency
# at the start and the end of every concurrent marking slice.
C = "crates/jdruby-gc/src/collect.rs"
EDITS = [
(C, """        // byte 1 of the header holds the GC bits (GC_MARK = bit 0 of it)
        const M: u8 = (GC_MARK >> 8) as u8;
        let gb = core::sync::atomic::AtomicU8::from_ptr((p as *mut u8).add(1));
        if gb.fetch_or(M, Ordering::AcqRel) & M != 0 {
            return;
        }""", """        // byte 1 of the header holds the GC bits (GC_MARK = bit 0 of it)
        const M: u8 = (GC_MARK >> 8) as u8;
        let gb = core::sync::atomic::AtomicU8::from_ptr((p as *mut u8).add(1));
        if gb.fetch_or(M, Ordering::AcqRel) & M != 0 {
            return;
        }
        if conc_check_on() {
            lock(&CONC_SEEN).insert(p as usize, (f, core::ptr::read_volatile(&(*p).flags)));
        }"""),
(C, """unsafe fn check_header_marks(h: &Heap) {""", """/// Debug (`JDRUBY_GC_CONC_CHECK`): objects marked by markers in this cycle:
/// header before the mark, header right after it.
static CONC_SEEN: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<usize, (u64, u64)>>> = std::sync::LazyLock::new(Default::default);
unsafe fn check_header_marks(h: &Heap) {"""),
(C, """            let b = block_of(p);
            eprintln!(
                "  {p:#x} flags={:#x} line_mark={} block_young={} = {}",""", """            let b = block_of(p);
            if let Some((f0, f1)) = lock(&CONC_SEEN).get(&p).copied() {
                eprintln!("    marked by a marker: header before {f0:#x}, after {f1:#x}");
            } else {
                eprintln!("    not marked by a marker (pause)");
            }
            eprintln!(
                "  {p:#x} flags={:#x} line_mark={} block_young={} = {}","""),
(C, """    crate::conc::fresh_end();""", """    crate::conc::fresh_end();
    if conc_check_on() {
        lock(&CONC_SEEN).clear();
    }"""),
(C, """unsafe fn check_header_marks(h: &Heap) {""", """fn conc_check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CONC_CHECK").as_deref() == Ok("1"))
}
static CHECK_WHERE: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");
unsafe fn check_header_marks_at(h: &Heap, at: &'static str) {
    if conc_check_on() {
        let prev = core::mem::replace(&mut *lock(&CHECK_WHERE), at);
        if std::env::var_os("JDRUBY_GC_CONC_CHECK_TRACE").is_some() {
            eprintln!("JDGC conc check at {at} (previous {prev})");
        }
        check_header_marks(h);
    }
}
unsafe fn check_header_marks(h: &Heap) {"""),
(C, """    if !bad.is_empty() {
        eprintln!("JDGC verify (concurrent): mark_conc line marks seen""", """    if !bad.is_empty() {
        eprintln!("JDGC verify (concurrent): last check passed at {:?}", *lock(&CHECK_WHERE));
        eprintln!("JDGC verify (concurrent): mark_conc line marks seen"""),
(C, """    let (cs, cr, cstw, cm) = crate::conc::take();
    let cfresh = crate::conc::take_fresh();""", """    let (cs, cr, cstw, cm) = crate::conc::take();
    let cfresh = crate::conc::take_fresh();
    check_header_marks_at(h, "slice start (markers stopped)");"""),
(C, """            let rg = core::mem::take(&mut v.ranges);
            drop(v);
            crate::conc::give(st, rg, left);""", """            let rg = core::mem::take(&mut v.ranges);
            drop(v);
            check_header_marks_at(h, "slice end (before give)");
            crate::conc::give(st, rg, left);"""),
(C, """            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            crate::conc::give(st, core::mem::take(&mut v.ranges), left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: 0, roots_pending };""", """            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            check_header_marks_at(h, "marking start (before give)");
            crate::conc::give(st, core::mem::take(&mut v.ranges), left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: 0, roots_pending };"""),
]
