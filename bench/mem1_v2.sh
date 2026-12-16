#!/usr/bin/env bash
# mem1: unit test, fork/kill test, bench, rails before/after
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error"; cargo build --release -p jdruby 2>&1 | tail -1
B=$CARGO_TARGET_DIR/release/jdruby
cargo test --release -p jdruby-codegen 2>&1 | grep -E "link_and_call|test result|panicked" | head -5
echo "== fork/kill"
for t in 1 2; do
  MEM1_TAG=$$ JDRUBY_TIER=$t JDRUBY_JIT_SERVER_LOG=1 timeout 120 $B tools/mem1_fork.rb 2>&1; echo "rc=$?"
done
~/jdruby/ref/bin/ruby tools/mem1_fork.rb 2>&1 | grep -v killed
echo "== bench"
bash bench/mem1_bench.sh
echo "== rails"
for i in 1 2 3; do echo "-- after $i"; JD=$B W=$HOME/jdruby/mem1-rails PORT=3593 bash tools/gem_rails_app.sh 2>&1 | grep -E "FAIL|fails|measure"; done
echo "-- before"; JDRUBY_JIT_SERVER=0 MIMALLOC_ARENA_EAGER_COMMIT=1 JD=$B W=$HOME/jdruby/mem1-rails PORT=3593 bash tools/gem_rails_app.sh 2>&1 | grep -E "FAIL|fails|measure"
uptime
