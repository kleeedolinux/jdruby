#!/usr/bin/env bash
# rt21: interleaved A/B of the allocation benchmarks (one binary, env variants), peak RSS,
# wall, GC pause total/max. Run INSIDE the quiet lane:
#   bash tools/quiet.sh bash bench/gc/rt21_benchab.sh <binary> <rounds> "<env A>" "<env B>" ...  ("-" = none)
J="${1:?binary}"; R="${2:-3}"; shift 2
for r in $(seq "$R"); do
  for b in kernels/binary_trees micro/hash_ops micro/array_ops micro/string_build; do
    i=0
    for v in "$@"; do
      i=$((i + 1))
      [ "$v" = "-" ] && v=""
      # shellcheck disable=SC2086
      o=$( { /usr/bin/time -f "MAXRSS %M WALL %e" env $v JDRUBY_GC_STATS=1 "$J" "bench/$b.rb" >/dev/null; } 2>&1 )
      pk=$(echo "$o" | grep MAXRSS | awk '{printf "%.0f", $2/1024}')
      wall=$(echo "$o" | grep MAXRSS | awk '{print $4}')
      pa=$(echo "$o" | grep "pauses all" | awk '{print $6, $7, $8}')
      echo "r$r $(basename $b) v$i [${v:-default}] peak_mb=$pk wall=$wall pauses $pa"
    done
  done
done
