# rt23 patch 3: concurrent-marking census line, assist counter.
C = "crates/jdruby-gc/src/collect.rs"
L = "crates/jdruby-gc/src/lib.rs"
EDITS = [
(L, """        let sw = collect::STACK_WORDS.load(Ordering::Relaxed);
        let ss = collect::STACK_SCANS.load(Ordering::Relaxed).max(1);""", """        cpu_line.push_str(&conc::census_line());
        let sw = collect::STACK_WORDS.load(Ordering::Relaxed);
        let ss = collect::STACK_SCANS.load(Ordering::Relaxed).max(1);"""),
(C, """                crate::conc::ASSIST.store(runaway, Ordering::Relaxed);""", """                crate::conc::ASSIST.store(runaway, Ordering::Relaxed);
                if runaway {
                    crate::conc::ASSISTS.fetch_add(1, Ordering::Relaxed);
                }"""),
]
