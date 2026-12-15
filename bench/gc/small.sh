#!/usr/bin/env bash
# RSS / GC summary of the small allocation-heavy benchmarks (one line each):
#   bash bench/gc/small.sh <binary> [env assignments...]
# Columns: peak RSS, wall, minor faults, GC heap at exit, live, pauses p99,
# mutator utilisation, young/full counts, released blocks.
set -u
JD="$1"; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
printf "%-14s %7s %6s %7s %8s %7s %8s %6s %9s %8s %6s\n" program rss_mb wall_s minflt peak_mb live_mb p99_ms util young/full released growth
for f in kernels/binary_trees micro/array_ops micro/hash_ops micro/string_build micro/alloc; do
  o=$(env "$@" JDRUBY_GC_STATS=1 /usr/bin/time -f "TIME %M %e %R" "$JD" "$ROOT/bench/$f.rb" 2>&1 >/dev/null)
  t=$(echo "$o" | grep '^TIME'); s=$(echo "$o" | grep '^JDGC: young=')
  p=$(echo "$o" | grep '^JDGC pauses all' | sed -E 's/.*p99=([0-9.]+)ms.*/\1/')
  u=$(echo "$o" | grep -o 'mutator_util=[0-9.]*%' | cut -d= -f2)
  g() { echo "$s" | grep -o "$1=[0-9.]*" | head -1 | cut -d= -f2; }
  read -r _ kb wall flt <<< "$t"
  pk=$(g peak_heap_mb); [ -z "$pk" ] && pk="($(g heap_mb))"
  printf "%-14s %7s %6s %7s %8s %7s %8s %6s %9s %8s %6s\n" "$(basename $f)" "$((kb / 1024))" "$wall" "$flt" "$pk" "$(g live_mb)" "${p:--}" "${u:--}" "$(g young)/$(g full)" "$(g released_blocks)" "$(g growth)"
done
