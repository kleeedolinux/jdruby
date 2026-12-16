#!/usr/bin/env bash
# yj1: correctness matrix for JDRUBY_BBV (box only)
B=$CARGO_TARGET_DIR/release/jdruby
for e in 0 1; do
  for t in 0 1 2; do
    echo "BBV=$e TIER=$t: $(JDRUBY_BBV=$e JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | tail -1)"
  done
  echo "BBV=$e stdlib: $(JDRUBY_BBV=$e timeout 1800 bash tools/stdlib_test.sh $B 2>&1 | tail -1)"
  echo "BBV=$e stdlib STRESS: $(JDRUBY_BBV=$e JDRUBY_GC_STRESS=1 timeout 3600 bash tools/stdlib_test.sh $B 2>&1 | tail -1)"
done
echo "cli BBV=1: $(JDRUBY_BBV=1 timeout 1800 cargo test --release -p jdruby --test cli 2>&1 | grep 'test result' | tail -1)"
