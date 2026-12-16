#!/usr/bin/env bash
# mem1: interleaved A/B (in-process vs server) on the benchmarks that moved
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A8; cargo build --release -p jdruby 2>&1 | tail -1
B=$CARGO_TARGET_DIR/release/jdruby
cargo test --release -p jdruby-codegen 2>&1 | grep -E "link_and_call|test result|panicked" | head -5
uptime
for s in annot/arith_annot annot/float_annot kernels/mandelbrot micro/fib kernels/nbody; do
  a=99; b=99
  for i in 1 2 3 4 5; do
    t=$( { /usr/bin/time -f %e env JDRUBY_JIT_SERVER=0 $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $a" | bc) = 1 ] && a=$t
    t=$( { /usr/bin/time -f %e $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $b" | bc) = 1 ] && b=$t
  done
  echo "$s inproc=$a server=$b"
done
uptime
echo "== cgtime arith_annot"
JDRUBY_CGTIME=1 JDRUBY_JIT_SERVER=0 $B bench/annot/arith_annot.rb 2>&1 >/dev/null | head -8
echo "--"
JDRUBY_CGTIME=1 $B bench/annot/arith_annot.rb 2>&1 >/dev/null | head -8
echo "== no server available"
JDRUBY_JIT_SERVER_EXE=/nonexistent JDRUBY_JIT_SERVER_LOG=1 /usr/bin/time -f "%e s %M KB" $B bench/micro/fib.rb 2>&1 | tail -4
JDRUBY_JIT_SERVER_EXE=/nonexistent JDRUBY_TIER=2 $B tools/mem1_fork.rb 2>&1 | tail -3
