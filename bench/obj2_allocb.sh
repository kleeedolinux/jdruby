#!/usr/bin/env bash
# obj2: peak RSS + time of the four allocation benchmarks, jdruby vs CRuby+YJIT, best of N.
#   bash bench/obj2_allocb.sh <jdruby> [N]
ROOT="$(cd "$(dirname "$0")/.." && pwd)"; cd "$ROOT"
B="$1"; N="${2:-3}"
export JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0
for f in bench/micro/hash_ops.rb bench/micro/array_ops.rb bench/micro/string_build.rb bench/kernels/binary_trees.rb; do
  for impl in jd yjit; do
    best=""; bkb=""
    for i in $(seq 1 "$N"); do
      if [ $impl = jd ]; then cmd="$B $f"; else cmd="$HOME/jdruby/ref/bin/ruby --yjit $f"; fi
      /usr/bin/time -o /tmp/obj2_ab2.t -f "%M %e" $cmd > /dev/null 2>&1
      read -r kb s < <(tail -1 /tmp/obj2_ab2.t)
      if [ -z "$best" ] || [ "$(echo "$s < $best" | bc)" = 1 ]; then best=$s; fi
      if [ -z "$bkb" ] || [ "$kb" -lt "$bkb" ]; then bkb=$kb; fi
    done
    echo "$(basename $f .rb) $impl: $((bkb / 1024)) MB ${best} s"
  done
done
