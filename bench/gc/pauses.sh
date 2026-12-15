#!/usr/bin/env bash
# Pause table: max/p99 of every pause (JDRUBY_GC_STATS=1) and RSS for each
# program in bench/micro and bench/kernels.
#   bash bench/gc/pauses.sh <jdruby-binary>
J="${1:?usage: pauses.sh <binary>}"
printf "%-16s %6s %8s %8s %8s %7s\n" prog n p99_ms max_ms wall_s rss_mb
for f in bench/micro/*.rb bench/kernels/*.rb; do
  o=$( { /usr/bin/time -f "RSS %M" env JDRUBY_GC_STATS=1 "$J" "$f" >/dev/null; } 2>&1 )
  l=$(echo "$o" | grep "pauses all")
  n=$(echo "$l" | sed -n 's/.*n=\([0-9]*\).*/\1/p')
  p99=$(echo "$l" | sed -n 's/.*p99=\([0-9.]*\)ms.*/\1/p')
  mx=$(echo "$l" | sed -n 's/.*max=\([0-9.]*\)ms.*/\1/p')
  w=$(echo "$o" | sed -n 's/.*wall=\([0-9.]*\)s.*/\1/p')
  r=$(echo "$o" | sed -n 's/^RSS \([0-9]*\)/\1/p')
  printf "%-16s %6s %8s %8s %8s %7s\n" "$(basename "$f" .rb)" "${n:-0}" "${p99:--}" "${mx:--}" "${w:--}" "$((${r:-0} / 1024))"
done
