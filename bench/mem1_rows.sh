#!/usr/bin/env bash
# mem1: interleaved best-of-7 on the rows that looked off (cache vs no cache)
cd ~/jdruby/mem1 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
for s in annot/fstr_frozen micro/loop_int annot/float_plain annot/arith_plain micro/string_build; do
  a=99; b=99; c=99
  for i in 1 2 3 4 5 6 7; do
    t=$( { /usr/bin/time -f %e env JDRUBY_JIT_SERVER=0 $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $a" | bc) = 1 ] && a=$t
    t=$( { /usr/bin/time -f %e $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $b" | bc) = 1 ] && b=$t
    t=$( { /usr/bin/time -f %e env JDRUBY_JIT_CACHE=0 $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $c" | bc) = 1 ] && c=$t
  done
  echo "$s inproc=$a cache=$b nocache=$c"
done
uptime
JDRUBY_TIERLOG=1 $B bench/micro/loop_int.rb 2>&1 | head; echo; JDRUBY_TIERLOG=1 JDRUBY_JIT_CACHE=0 $B bench/micro/loop_int.rb 2>&1 | head
