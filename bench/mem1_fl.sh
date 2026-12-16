#!/usr/bin/env bash
# mem1: MCJIT's target machine in the server
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A12
B=$CARGO_TARGET_DIR/release/jdruby
uptime
for r in 1 2; do
for v in "JDRUBY_JIT_SERVER=0" "X=1" "JDRUBY_JIT_MCJIT_TM=0"; do
  echo -n "$v: "; env $v $B bench/mem1_osr.rbx 10000000 2>&1 >/dev/null
done
done
for s in annot/float_annot annot/arith_annot kernels/nbody micro/method_call; do
for v in "JDRUBY_JIT_SERVER=0" "X=1"; do
  best=99; for i in 1 2 3 4 5; do t=$( { /usr/bin/time -f %e env $v $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $best" | bc) = 1 ] && best=$t; done
  echo "$s $v $best"
done
done
