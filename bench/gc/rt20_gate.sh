#!/usr/bin/env bash
# rt20: the GC gate on the slot's release build (run from the slot dir under nohup).
#   bash bench/gc/rt20_gate.sh <outdir> [railsnew_runs=20] [parallel=4]
# Steps: gc unit tests, conform tiers 0/1/2 + tier 1 STRESS+VERIFY, stdlib tests,
# gem_rails_app.sh, fresh rails-new loop with JDRUBY_HASH_CHECK + JDRUBY_GC_CHECK_LARGE.
set -u
O="${1:?outdir}"; N="${2:-20}"; P="${3:-4}"
[ -f ~/.cargo/env ] && . ~/.cargo/env
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-120000}"
# the mechanisms under test (default off in the tree until this passes)
export JDRUBY_GC_YOUNG_ROOTS="${JDRUBY_GC_YOUNG_ROOTS:-1}"
mkdir -p "$O"
B="$HOME/jdruby/rt20-bin/jdruby"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
step unit; cargo test --release -p jdruby-gc > "$O/unit.log" 2>&1; grep -h "test result" "$O/unit.log" | head -1 >> "$O/progress.log"
step conform
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)"; done > "$O/conform.log" 2>&1
echo "tier 1 stress+verify: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=1 timeout 3600 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)" >> "$O/conform.log"
cat "$O/conform.log" >> "$O/progress.log"
step stdlib; timeout 3600 bash tools/stdlib_test.sh "$B" > "$O/stdlib.log" 2>&1; tail -3 "$O/stdlib.log" >> "$O/progress.log"
step rails_app; timeout 3600 bash tools/gem_rails_app.sh "$B" > "$O/rails_app.log" 2>&1; grep -h "fails:" "$O/rails_app.log" | tail -1 >> "$O/progress.log"
step railsnew
for k in $(seq "$P"); do
  JD="$B" bash bench/gc/rt18_fresh.sh "rt20-$k" $(( (N + P - 1) / P )) JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$O/railsnew-$k.log" 2>&1 &
done
wait
cat "$O"/railsnew-*.log >> "$O/progress.log"
grep -l "check-large\|HASH_CHECK\|hash check" "$HOME"/jdruby/rt18-loop/rt20-*/*.log 2>/dev/null | head >> "$O/progress.log"
step done
