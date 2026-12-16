#!/usr/bin/env bash
# cg27: the gate (run on the box from the slot): bash tools/cg27_gate.sh <binary> [quick]
set -u
B="$1"; Q="${2:-}"
cd "$(dirname "$0")/.." || exit 1
for t in 0 1 2; do echo "conform tier $t: $(JDRUBY_TIER=$t timeout 1200 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"; done
echo "conform lazy2: $(JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 timeout 1200 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"
echo "conform t1 stress: $(JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 timeout 1800 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"
echo "stdlib: $(timeout 1500 bash tools/stdlib_test.sh $B 2>&1 | grep TOTAL)"
[ "$Q" = quick ] && exit 0
echo "unit: $(timeout 1500 cargo test --release -p jdruby-lower -p jdruby-ir -p jdruby 2>&1 | grep -E 'test result' | awk '{p+=$4; f+=$6} END {print p" passed "f" failed"}')"
rm -rf $HOME/jdruby/cg27rapp; for m in cold warm; do echo "rails app $m: $(JD=$B W=$HOME/jdruby/cg27rapp PORT=$((6700 + RANDOM % 200)) timeout 2400 bash tools/gem_rails_app.sh 2>&1 | grep -a -i -E "fails:|FAIL" | tail -3 | tr '\n' ' ')"; done
