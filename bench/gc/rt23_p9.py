# rt23 patch 9 (debug): catch concurrent clearing overlapping marking.
C = "crates/jdruby-gc/src/collect.rs"
EDITS = [
(C, """    while let Some(b) = blocks.pop() {
        for wi in 0..(BLOCK_SIZE / GRANULE / 64) {
            let wp = AtomicU64::from_ptr((b + OFF_MARK_BM + wi * 8) as *mut u64);""", """    while let Some(b) = blocks.pop() {
        if CONC_PHASE.load(Ordering::SeqCst) != 1 {
            eprintln!("JDGC conc: clearing block {b:#x} while phase={} (marking started)\\n{}", CONC_PHASE.load(Ordering::SeqCst), std::backtrace::Backtrace::force_capture());
            std::process::abort();
        }
        for wi in 0..(BLOCK_SIZE / GRANULE / 64) {
            let wp = AtomicU64::from_ptr((b + OFF_MARK_BM + wi * 8) as *mut u64);"""),
(C, """pub(crate) unsafe fn conc_clear(mut blocks: Vec<usize>, mut large: Vec<usize>) -> (Vec<usize>, Vec<usize>) {""", """/// Debug: 1 = clearing handed to markers, 2 = marking started.
pub(crate) static CONC_PHASE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
pub(crate) unsafe fn conc_clear(mut blocks: Vec<usize>, mut large: Vec<usize>) -> (Vec<usize>, Vec<usize>) {"""),
(C, """                let rest: Vec<usize> = blocks.drain(*next..).collect();
                crate::conc::give_clear(rest, core::mem::take(large));""", """                let rest: Vec<usize> = blocks.drain(*next..).collect();
                CONC_PHASE.store(1, Ordering::SeqCst);
                crate::conc::give_clear(rest, core::mem::take(large));"""),
(C, """        // Marking starts: remembered objects of before are meaningless now""", """        CONC_PHASE.store(2, Ordering::SeqCst);
        // Marking starts: remembered objects of before are meaningless now"""),
]
