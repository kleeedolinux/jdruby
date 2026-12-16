#!/usr/bin/env bash
# Promotion / old-space sweep: per setting (interleaved runs) the CPU, wall,
# RSS, full cycles, promoted objects and promoted garbage per full cycle.
#   bash bench/gc/promo.sh <binary> <bench.rb> <runs> "<label>=<VAR=val ...>" ...
set -u
J="$1"; B="$2"; N="$3"; shift 3
TF=$(mktemp)
uptime
for i in $(seq "$N"); do
  for spec in "$@"; do
    l="${spec%%=*}"; e="${spec#*=}"
    o=$( { /usr/bin/time -o "$TF" -f "%e %U %S %M" env $e JDRUBY_GC_STATS=1 "$J" "$B" >/dev/null; } 2>&1 )
    read -r ow ou os om < <(tail -1 "$TF")
    full=$(echo "$o" | sed -n 's/^JDGC: .* full=\([0-9]*\).*/\1/p')
    heap=$(echo "$o" | sed -n 's/^JDGC: .* heap_mb=\([0-9.]*\).*/\1/p')
    pt=$(echo "$o" | sed -n 's/^JDGC: .* pause_total=\([0-9.]*\)ms.*/\1/p')
    mx=$(echo "$o" | sed -n 's/^JDGC pauses cpu .* max=\([0-9.]*\)ms.*/\1/p')
    old=$(echo "$o" | sed -n 's/^JDGC old //p')
    printf "%s wall=%s cpu=%s rss=%d heap=%s full=%s pause_total=%s cpu_max=%s %s\n" "$l" "$ow" "$(echo "$ou + $os" | bc -l)" "$((om / 1024))" "$heap" "$full" "$pt" "$mx" "$old" | tee -a "$TF.all"
  done
done
# means per label
for spec in "$@"; do
  l="${spec%%=*}"
  grep "^$l " "$TF.all" | sed 's/[a-z_]*=//g' | awk -v l="$l" '{w+=$2; c+=$3; r+=$4; h+=$5; f+=$6; p+=$7; if ($8>m) m=$8; n++} END{printf "MEAN %-8s n=%d wall=%.3f cpu=%.3f rss=%.1f heap=%.1f full=%.2f pause_total=%.1f cpu_max_max=%.3f\n", l, n, w/n, c/n, r/n, h/n, f/n, p/n, m}'
done
rm -f "$TF" "$TF.all"
uptime
