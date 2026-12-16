#!/usr/bin/env bash
# Pause table: max/p99/p999 of every pause (JDRUBY_GC_STATS=1) and RSS for each
# program in bench/micro and bench/kernels (or the files given after the
# binary). With JDRUBY_GC_PAUSE_LIMIT_US set, also the pauses over the limit
# (over = CPU-bound, desch = over in wall time only, i.e. descheduled).
#   bash bench/gc/pauses.sh <jdruby-binary> [files...]
J="${1:?usage: pauses.sh <binary> [files...]}"; shift
[ $# -gt 0 ] || set -- bench/micro/*.rb bench/kernels/*.rb
printf "%-16s %6s %8s %8s %8s %8s %7s %5s %5s\n" prog n p99_ms p999_ms max_ms wall_s rss_mb over desch
for f in "$@"; do
  o=$( { /usr/bin/time -f "RSS %M" env JDRUBY_GC_STATS=1 "$J" "$f" >/dev/null; } 2>&1 )
  l=$(echo "$o" | grep "pauses all")
  n=$(echo "$l" | sed -n 's/.*n=\([0-9]*\).*/\1/p')
  p99=$(echo "$l" | sed -n 's/.*p99=\([0-9.]*\)ms.*/\1/p')
  p999=$(echo "$o" | grep "pauses cpu" | sed -n 's/.*p999=\([0-9.]*\)ms.*/\1/p')
  mx=$(echo "$l" | sed -n 's/.*max=\([0-9.]*\)ms.*/\1/p')
  w=$(echo "$o" | sed -n 's/.*wall=\([0-9.]*\)s.*/\1/p')
  r=$(echo "$o" | sed -n 's/^RSS \([0-9]*\)/\1/p')
  ov=$(echo "$o" | sed -n 's/.*pause_limit.* over=\([0-9]*\).*/\1/p')
  od=$(echo "$o" | sed -n 's/.*over_descheduled=\([0-9]*\).*/\1/p')
  printf "%-16s %6s %8s %8s %8s %8s %7s %5s %5s\n" "$(basename "$f" .rb)" "${n:-0}" "${p99:--}" "${p999:--}" "${mx:--}" "${w:--}" "$((${r:-0} / 1024))" "${ov:--}" "${od:--}"
done
