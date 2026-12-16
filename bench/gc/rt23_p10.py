# rt23 patch 10: sampled verification for soaks (JDRUBY_GC_VERIFY_EVERY=n:
# with JDRUBY_GC_VERIFY, verify only every n-th young collection; full
# cycles always).
C = "crates/jdruby-gc/src/collect.rs"
EDITS = [
(C, """unsafe fn young_finish(h: &mut Heap, pz: Pause, aging: Vec<*mut Header>, rem: Vec<*mut Header>, marked: u64) {""", """/// `JDRUBY_GC_VERIFY_EVERY=n` (with `JDRUBY_GC_VERIFY`): verify every n-th
/// young collection only (soaks); full cycles are always verified.
fn verify_young_now() -> bool {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static K: AtomicU64 = AtomicU64::new(0);
    let n = *N.get_or_init(|| std::env::var("JDRUBY_GC_VERIFY_EVERY").ok().and_then(|s| s.parse().ok()).unwrap_or(1).max(1));
    n == 1 || K.fetch_add(1, Ordering::Relaxed) % n == 0
}

unsafe fn young_finish(h: &mut Heap, pz: Pause, aging: Vec<*mut Header>, rem: Vec<*mut Header>, marked: u64) {"""),
(C, """    let n_aging = aging.len();
    if h.cfg.verify {
        verify(h, &pz.tg, "young");
    }""", """    let n_aging = aging.len();
    if h.cfg.verify && verify_young_now() {
        verify(h, &pz.tg, "young");
    }"""),
]
