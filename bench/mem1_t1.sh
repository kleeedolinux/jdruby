#!/usr/bin/env bash
# mem1: build + smoke-test the compile server
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^(error|warning: unused)|-->|^\s+\|" | head -60
cargo build --release -p jdruby 2>&1 | tail -1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
for s in fib loop_int; do
  echo "== $s"
  JDRUBY_JIT_SERVER_LOG=1 JDRUBY_CGTIME=1 timeout 60 $B bench/micro/$s.rb | tail -2
  python3 bench/mem1_smaps.py $B bench/micro/$s.rb | grep -E "TOTAL|VmHWM|libLLVM|mimalloc|^\[anon"
  echo "-- in-process"; python3 bench/mem1_smaps.py $B bench/micro/$s.rb JDRUBY_JIT_SERVER=0 | grep -E "VmHWM"
done
pgrep -af compile-server
for t in 0 1 2; do JDRUBY_TIER=$t timeout 900 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1; done
