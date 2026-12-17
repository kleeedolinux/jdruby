#!/usr/bin/env bash
# cg30: the gate on one binary (run from the slot on the box; not lane work).
#   bash bench/cg30_gate.sh <binary>
B="${1:?binary}"
cd "$(dirname "$0")/.." || exit 1
echo "== binary $(md5sum "$B" | cut -c1-8)"
for t in 0 1 2; do echo "conform t$t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"; done
echo "conform lazy2+check: $(JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"
echo "conform t1 stress: $(JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"
echo "stdlib: $(bash tools/stdlib_test.sh "$B" 2>&1 | grep -E "TOTAL|fail " | tr '\n' ' ')"
echo "cli: $(cargo test --release -p jdruby 2>&1 | grep -E "^test result" | tr '\n' ' ')"
echo "lower/ir: $(cargo test --release -p jdruby-lower -p jdruby-ir 2>&1 | grep -E "^test result" | tr '\n' ' ')"
for m in cold warm; do echo "rails_app $m: $(JD="$B" W="$HOME/cg30b/railsapp" PORT=28310 bash tools/gem_rails_app.sh 2>&1 | grep -E "fails:" | tail -1)"; done
echo "crash: $(JD="$B" OUT=$HOME/cg30b/camp bash tools/crash_campaign.sh app_flow 80 4 2>&1 | tail -3 | tr '\n' ' ')"
