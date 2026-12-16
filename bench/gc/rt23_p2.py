# rt23 patch 2: unit tests for concurrent marking.
T = "crates/jdruby-gc/src/tests.rs"
EDITS = [
(T, """fn young_active() -> bool {
    matches!(heap::lock_heap(thread::current()).cycle, collect::Cycle::Young(_))
}
""", """/// rt23: the same mutation rounds with concurrent marking (conc.rs): the
/// marker thread traces while this thread moves payloads from untraced
/// nodes into traced ones; the verifier (on in tests) checks every cycle.
/// `stress`: the marker sleeps / yields at random points.
unsafe fn concurrent_rounds(stress: bool, rounds: u64) {
    crate::conc::FORCE.store(1, Ordering::Relaxed);
    crate::conc::STRESS_FORCE.store(stress, Ordering::Relaxed);
    set_kind_concurrent(TK, true);
    let c0 = crate::conc::HANDOVERS.load(Ordering::Relaxed);
    let m0 = crate::conc::MARKED.load(Ordering::Relaxed);
    for k in 0..rounds {
        incremental_round(0x51ed_270b_27a1_c3e5 ^ k ^ (stress as u64) << 40, 3000, k % 2 == 0);
        clear_roots();
    }
    let c = crate::conc::HANDOVERS.load(Ordering::Relaxed) - c0;
    let m = crate::conc::MARKED.load(Ordering::Relaxed) - m0;
    crate::conc::FORCE.store(0, Ordering::Relaxed);
    crate::conc::STRESS_FORCE.store(false, Ordering::Relaxed);
    set_kind_concurrent(TK, false);
    assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    // (the marker may get no CPU on a loaded machine: only the handover is required)
    assert!(c > 0, "no work was handed to the markers (handovers {c}, traced {m})");
}

#[test]
fn concurrent_cycle_with_mutation() {
    with_thread(|| unsafe { concurrent_rounds(false, 10) });
}

#[test]
fn concurrent_cycle_with_mutation_stress() {
    with_thread(|| unsafe { concurrent_rounds(true, 6) });
}

fn young_active() -> bool {
    matches!(heap::lock_heap(thread::current()).cycle, collect::Cycle::Young(_))
}
"""),
]
