#!/usr/bin/env bash
# mem1: build release and attribute fib RSS (default tiers, TIER=0, trim off)
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | tail -2
B=$CARGO_TARGET_DIR/release/jdruby
uptime
for s in fib loop_int; do
  echo "== $s default"; python3 bench/mem1_smaps.py $B bench/micro/$s.rb
  echo "== $s TIER=0"; python3 bench/mem1_smaps.py $B bench/micro/$s.rb JDRUBY_TIER=0
done
echo "== fib TRIM=0"; python3 bench/mem1_smaps.py $B bench/micro/fib.rb JDRUBY_LLVM_TRIM=0
