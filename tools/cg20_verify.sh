#!/bin/bash
# cg20: full verification on one binary ($CARGO_TARGET_DIR/release/jdruby)
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A10 | head -40
B=$CARGO_TARGET_DIR/release/jdruby
ls -la $B; uptime
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1)"; done
echo "stdlib: $(bash tools/stdlib_test.sh $B | tail -1)"
for f in tests/lang/19_annotations/*.rb; do
  ~/jdruby/ref/bin/ruby -I shim/jdruby-annotations/lib $f > /tmp/cg20_r.txt 2>&1
  for t in 0 1 2; do JDRUBY_TIER=$t $B $f > /tmp/cg20_j.txt 2>&1; cmp -s /tmp/cg20_r.txt /tmp/cg20_j.txt && echo "$f tier$t same" || { echo "$f tier$t DIFF"; diff /tmp/cg20_r.txt /tmp/cg20_j.txt | head -5; }; done
done
cargo test --release -p jdruby --test cli 2>&1 | grep -E "^test result|FAILED|panicked" | head -20
cargo test --release -p jdruby-opt -p jdruby-ir -p jdruby-lower 2>&1 | grep -E "^test result|FAILED|panicked|^error" | head -20
uptime
