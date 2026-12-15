#!/usr/bin/env bash
# Interleaved A/B wall-time comparison of one benchmark (noisy shared box):
#   bash bench/gc/ab.sh <bench.rb> <runs> <binA> <binB> [env assignments...]
# Prints the median and min wall seconds, peak RSS (MB) and minor faults per binary.
set -u
B="$1"; N="$2"; A="$3"; C="$4"; shift 4
declare -A W R F
for i in $(seq "$N"); do
  for x in "$A" "$C"; do
    tf=$(mktemp)
    env "$@" /usr/bin/time -o "$tf" -f "%e %M %R" "$x" "$B" >/dev/null 2>&1
    read -r w r f < "$tf"; rm -f "$tf"
    W[$x]+="$w "; R[$x]+="$r "; F[$x]+="$f "
  done
done
for x in "$A" "$C"; do
  med=$(echo ${W[$x]} | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}')
  mn=$(echo ${W[$x]} | tr ' ' '\n' | sort -n | head -1)
  rss=$(echo ${R[$x]} | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print int(a[int((NR+1)/2)]/1024)}')
  flt=$(echo ${F[$x]} | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}')
  echo "$(basename $x): wall median ${med}s min ${mn}s rss ${rss}MB minflt $flt"
done
