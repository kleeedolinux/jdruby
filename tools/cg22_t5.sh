#!/bin/bash
# cg22: build; cli; conform x3; conform under the lazy stress/check mode;
# Rails boot A/B (app from cg22_boot.sh)
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A12 | head -60
B=$CARGO_TARGET_DIR/release/jdruby
ls -la $B || exit 1
uptime
cargo test --release -p jdruby --test cli 2>&1 | grep -E "^test result|FAILED|panicked|left:|right:" | head -20
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1)"; done
for t in 0 1; do echo "stress tier $t: $(JDRUBY_LAZY_WINDOW=0 JDRUBY_LAZY_CHECK=1 JDRUBY_LAZY_PARTIAL=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1)"; done
echo "stdlib: $(bash tools/stdlib_test.sh $B | tail -1)"
echo "stdlib stress: $(JDRUBY_LAZY_WINDOW=0 JDRUBY_LAZY_CHECK=1 JDRUBY_LAZY_PARTIAL=1 bash tools/stdlib_test.sh $B | tail -1)"
MKAPP=0 bash tools/cg22_boot.sh
