#!/usr/bin/env bash
# rt22: build + GC gate on the slot (run from the slot dir under nohup).
#   bash bench/gc/rt22_gate.sh <outdir> [railsnew_runs=20] [parallel=4]
# Builds target release jdruby, copies it to <outdir>/bin/jdruby, then:
# gc unit tests, conform tiers 0/1/2 + tier 1 STRESS+VERIFY, stdlib tests,
# gem_rails_app.sh, fresh rails-new loop with JDRUBY_HASH_CHECK + JDRUBY_GC_CHECK_LARGE.
set -u
O="${1:?outdir}"; N="${2:-20}"; P="${3:-4}"
[ -f ~/.cargo/env ] && . ~/.cargo/env
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-120000}"
mkdir -p "$O/bin"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
step build
cargo build --release -p jdruby > "$O/build.log" 2>&1 || { echo "BUILD FAILED rc=$?" >> "$O/progress.log"; tail -30 "$O/build.log" >> "$O/progress.log"; step done; exit 1; }
cp "${CARGO_TARGET_DIR:-target}/release/jdruby" "$O/bin/jdruby"
B="$O/bin/jdruby"
md5sum "$B" >> "$O/progress.log"
step unit; cargo test --release -p jdruby-gc > "$O/unit.log" 2>&1; grep -h "test result" "$O/unit.log" | head -1 >> "$O/progress.log"
step conform
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)"; done > "$O/conform.log" 2>&1
echo "tier 1 stress+verify: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=1 timeout 3600 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep -E "TOTAL|FAIL|TIMEOUT" | head -8)" >> "$O/conform.log"
cat "$O/conform.log" >> "$O/progress.log"
step stdlib; timeout 3600 bash tools/stdlib_test.sh "$B" > "$O/stdlib.log" 2>&1; tail -3 "$O/stdlib.log" >> "$O/progress.log"
step rails_app; JD="$B" W="$HOME/jdruby/rt22-railsapp" PORT=$((40000 + RANDOM % 9000)) timeout 3600 bash tools/gem_rails_app.sh > "$O/rails_app.log" 2>&1; grep -h "fails:" "$O/rails_app.log" | tail -1 >> "$O/progress.log"
step railsnew
for k in $(seq "$P"); do
  JD="$B" bash bench/gc/rt18_fresh.sh "rt22-$k" $(( (N + P - 1) / P )) JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$O/railsnew-$k.log" 2>&1 &
done
wait
cat "$O"/railsnew-*.log >> "$O/progress.log"
step done
