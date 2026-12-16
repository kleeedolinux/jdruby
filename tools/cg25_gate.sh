#!/usr/bin/env bash
# cg25: build (frame pointers) + the gate in the slot. Run on the box from ~/jdruby/cg25.
#   bash tools/cg25_gate.sh [quick|full]
set -u
MODE="${1:-quick}"
cd "$HOME/jdruby/cg25" || exit 4
RUSTFLAGS="-C force-frame-pointers=yes" cargo build --release -p jdruby 2>&1 | grep -E "^error" -A12 | head -40
B=$CARGO_TARGET_DIR/release/jdruby; ls -la "$B" || exit 5
for T in tests/lang/14_regexp/cg25_*.rb tools/cg25_tracepoint_line_hot.rb; do
  ~/jdruby/ref/bin/ruby "$T" > /tmp/cg25_ref.txt 2>&1
  for t in 0 1 2; do JDRUBY_TIER=$t timeout 60 "$B" "$T" > /tmp/cg25_t$t.txt 2>&1; cmp -s /tmp/cg25_ref.txt /tmp/cg25_t$t.txt && echo "same $t $T" || { echo "DIFF $t $T"; diff /tmp/cg25_ref.txt /tmp/cg25_t$t.txt | head; }; done
done
for t in 0 1 2; do echo -n "tier $t: "; JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL; done
[ "$MODE" = full ] || exit 0
echo -n "lazy2+check: "; JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
echo -n "gc stress t1: "; JDRUBY_GC_STRESS=1 JDRUBY_TIER=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
echo -n "re_cache=0: "; JDRUBY_RE_CACHE=0 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
bash tools/stdlib_test.sh $B 2>&1 | tail -2
RUSTFLAGS="-C force-frame-pointers=yes" cargo test --release -p jdruby --test cli 2>&1 | grep -E "test result|FAILED|failed" | head
