#!/usr/bin/env bash
# Heap-sizing sweep: wall and peak RSS (medians of interleaved runs) per
# benchmark and GC setting.
#   bash bench/gc/sizing.sh <binary> <runs> "<label>=<VAR=val ...>" ...
# ("base=" runs with no extra environment). Prints one line per program
# and label: med wall s, med RSS MB, and the deltas vs the first label.
set -u
J="$1"; N="$2"; shift 2
PROGS="${PROGS:-kernels/binary_trees micro/array_ops micro/hash_ops micro/string_build micro/alloc kernels/fannkuch}"
TF=$(mktemp)
uptime
for p in $PROGS; do
  declare -A W=() R=() C=()
  for i in $(seq "$N"); do
    for spec in "$@"; do
      l="${spec%%=*}"; e="${spec#*=}"
      /usr/bin/time -o "$TF" -f "%e %U %S %M" env $e "$J" "bench/$p.rb" >/dev/null 2>/dev/null
      read -r ow ou os om < <(tail -1 "$TF")
      W[$l]+="$ow "; R[$l]+="$om "; C[$l]+="$(echo "$ou + $os" | bc -l) "
    done
  done
  first=""
  for spec in "$@"; do
    l="${spec%%=*}"
    w=$(echo ${W[$l]} | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}')
    r=$(echo ${R[$l]} | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print int(a[int((NR+1)/2)]/1024)}')
    # CPU (user+sys, getrusage): mean, as the 10 ms tick makes medians coarse
    c=$(echo ${C[$l]} | tr ' ' '\n' | awk 'NF{s+=$1; n++} END{printf "%.4f", s/n}')
    if [ -z "$first" ]; then first="$w $r $c"; fi
    read -r fw fr fc <<< "$first"
    printf "%-22s %-10s wall=%6.3f (%+5.1f%%) cpu=%6.3f (%+5.1f%%) rss=%5d (%+4d)\n" "$p" "$l" "$w" "$(echo "($w - $fw) * 100 / $fw" | bc -l)" "$c" "$(echo "($c - $fc) * 100 / ($fc + 0.001)" | bc -l)" "$r" "$((r - fr))"
  done
  unset W R C
done
rm -f "$TF"
uptime
