#!/usr/bin/env bash
# yj5: dead-temps clearing A/B (JDRUBY_DEAD_TEMPS=0/1) on the quiet lane:
# binary_trees peak RSS + wall, method_call / block_yield wall. Interleaved rounds.
#   bash bench/yj5_dt.sh <rounds> [tier env, e.g. "JDRUBY_TIER=0"]
N=${1:-3}; TE=${2:-}
B=$CARGO_TARGET_DIR/release/jdruby
cd ~/jdruby/yj5 || exit 1
for r in $(seq 1 "$N"); do
  for d in 0 1; do
    for k in bench/kernels/binary_trees.rb bench/micro/method_call.rb bench/micro/block_yield.rb; do
      o=$(bash tools/quiet.sh env $TE JDRUBY_DEAD_TEMPS=$d /usr/bin/time -f "WALL %e RSS_KB %M" timeout 600 $B $k 2>&1 >/dev/null | grep -a WALL)
      echo "r$r DT=$d $TE $(basename $k) $o"
    done
  done
done
