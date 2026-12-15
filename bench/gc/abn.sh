#!/usr/bin/env bash
# Interleaved wall-time comparison of N commands on one benchmark (noisy box):
#   bash bench/gc/abn.sh <bench.rb> <runs> "<label>=<cmd...>" ...
# e.g. abn.sh bench/kernels/binary_trees.rb 7 "new=target/release/jdruby" \
#        "t0=env JDRUBY_GC_TENURE=0 target/release/jdruby" "yjit=$HOME/jdruby/ref/bin/ruby --yjit"
# Prints min and median wall seconds per label, and the load average.
set -u
B="$1"; N="$2"; shift 2
declare -A W
uptime
for i in $(seq "$N"); do
  for spec in "$@"; do
    l="${spec%%=*}"; c="${spec#*=}"
    s=$(date +%s%N); $c "$B" >/dev/null 2>&1; e=$(date +%s%N)
    W[$l]+="$(( (e - s) / 1000000 )) "
  done
done
for spec in "$@"; do
  l="${spec%%=*}"
  echo ${W[$l]} | tr ' ' '\n' | sort -n | awk -v l="$l" '{a[NR]=$1} END{printf "%-10s min=%.3f med=%.3f\n", l, a[1]/1000, a[int((NR+1)/2)]/1000}'
done
uptime
