#!/usr/bin/env bash
# compat4: A/B wall time of bench/micro block_yield + method_call (+ yj4/yj5 block tests) for
# two binaries, tiers 0/1/2, best of 3, on the quiet cores. Usage: compat4_bench.sh <old> <new>
cd "$(dirname "$0")/.." || exit 1
for f in bench/micro/block_yield.rb bench/micro/method_call.rb; do
  for t in 0 1 2; do
    for b in "$1" "$2"; do
      best=999999
      for i in 1 2 3; do
        s=$(date +%s%N); JDRUBY_TIER=$t timeout 300 bash tools/quiet.sh "$b" "$f" > /dev/null; e=$(date +%s%N)
        ms=$(( (e - s) / 1000000 )); [ $ms -lt $best ] && best=$ms
      done
      echo "$f tier$t $(basename $(dirname $b)): ${best} ms"
    done
  done
done
for f in bench/yj4_blocks_test.rb bench/yj5_blocks_test.rb; do
  for t in 0 1 2; do echo "$f tier$t: $(JDRUBY_TIER=$t timeout 300 "$2" "$f" 2>&1 | tail -1)"; done
done
