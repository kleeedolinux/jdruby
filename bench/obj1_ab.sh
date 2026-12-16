#!/usr/bin/env bash
# obj1: interleaved A/B, best of N: peak RSS MB and wall s per benchmark.
#   bash bench/obj1_ab.sh <binA> <binB> [N]
A="$1"; B="$2"; N="${3:-5}"
cd "$(dirname "$0")/.."
uptime
for f in bench/micro/hash_ops.rb bench/micro/array_ops.rb bench/micro/string_build.rb bench/kernels/binary_trees.rb; do
  for x in A B; do eval "bm_$x=999999; bt_$x=999"; done
  for i in $(seq 1 "$N"); do
    for x in A B; do
      bin=$A; [ $x = B ] && bin=$B
      o=$( { /usr/bin/time -f "%M %e" "$bin" "$f" > /dev/null; } 2>&1 | tail -1 )
      m=${o% *}; t=${o#* }
      eval "[ $m -lt \$bm_$x ] && bm_$x=$m"
      eval "t0=\$bt_$x"; if awk "BEGIN{exit !($t < $t0)}"; then eval "bt_$x=$t"; fi
    done
  done
  echo "$(basename $f .rb): A $((bm_A/1024)) MB $bt_A s | B $((bm_B/1024)) MB $bt_B s"
done
uptime
