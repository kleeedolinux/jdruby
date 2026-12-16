#!/usr/bin/env bash
# yj1: interleaved A/B (BBV=0 vs 1), baseline tier only, best of N: yj1_ab.sh N bench...
B=$CARGO_TARGET_DIR/release/jdruby
n=$1; shift
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
for b in "$@"; do
  best0=999; best1=999
  for i in $(seq "$n"); do
    for e in 0 1; do
      s=$(date +%s.%N)
      JDRUBY_BBV=$e JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp $B "$b" > /dev/null 2>&1
      t=$(echo "$(date +%s.%N) - $s" | bc)
      if [ $e = 0 ]; then best0=$(echo "if ($t < $best0) $t else $best0" | bc); else best1=$(echo "if ($t < $best1) $t else $best1" | bc); fi
    done
  done
  printf "%-28s bl %.3f  blbbv %.3f\n" "$b" "$best0" "$best1"
done
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
