#!/usr/bin/env bash
# obj1: release build + conform at the given tiers (+ stress tier 1 if S=1).
#   bash bench/obj1_t0.sh "0 1 2"
cd "$(dirname "$0")/.."
# tar keeps the uploader's mtimes: force cargo to see every source as new
find crates -name "*.rs" -exec touch {} +
if ! cargo build --release -p jdruby > /tmp/obj1_build.log 2>&1; then
  grep -E "^error" -A8 /tmp/obj1_build.log | head -30; echo "BUILD FAILED"; exit 1
fi
B="$CARGO_TARGET_DIR/release/jdruby"
D=~/jdruby/obj1-out/bin-$(basename "$PWD")
mkdir -p $D && cp "$B" $D/jdruby || { echo "COPY FAILED"; exit 1; }
B=$D/jdruby
for t in ${1:-0}; do
  echo "tier $t: $(JDRUBY_TIER=$t timeout 1200 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | tail -3 | tr '\n' ' ')"
done
if [ "${S:-0}" = 1 ]; then
  echo "stress t1: $(JDRUBY_GC_STRESS=1 JDRUBY_TIER=1 timeout 2400 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | tail -3 | tr '\n' ' ')"
fi
