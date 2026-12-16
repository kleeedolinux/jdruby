#!/usr/bin/env bash
# mem1: full verification on one binary (built here)
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" ; cargo build --release -p jdruby 2>&1 | tail -1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
echo "== fork/kill"
for t in 1 2; do
  MEM1_TAG=$$ JDRUBY_TIER=$t JDRUBY_JIT_SERVER_LOG=1 timeout 120 $B tools/mem1_fork.rb 2>&1; echo "rc=$?"
done
~/jdruby/ref/bin/ruby tools/mem1_fork.rb 2>&1 | grep -v killed
echo "== fallback check, tier 2 over tests/lang"
n=0; f=0
for x in tests/lang/*/*.rb; do n=$((n+1)); if JDRUBY_TIER=2 JDRUBY_JIT_SERVER_LOG=1 timeout 30 $B $x 2>&1 >/dev/null </dev/null | grep -q "in-process"; then f=$((f+1)); echo "FALLBACK $x"; fi; done
echo "files=$n fallbacks=$f"
echo "== conform"
for t in 0 1 2; do JDRUBY_TIER=$t timeout 1200 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1; done
JDRUBY_JIT_SERVER=0 JDRUBY_TIER=2 timeout 1200 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1
echo "== stdlib"
bash tools/stdlib_test.sh $B 2>&1 | tail -1
JDRUBY_GC_STRESS=1 bash tools/stdlib_test.sh $B 2>&1 | tail -1
echo "== cli"
cargo test --release -p jdruby --test cli 2>&1 | grep -E "test result|FAILED|panicked" | head
echo "== codegen unit"
cargo test --release -p jdruby-codegen 2>&1 | grep -E "test result|FAILED" | head
ls tests/aot
pgrep -af -- --compile-server | grep -c mem1
