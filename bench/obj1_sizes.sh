#!/usr/bin/env bash
# obj1: per-line bytes/object table of bench/obj1_sizes.rb for a binary.
#   bash bench/obj1_sizes.sh <bin>
cd "$(dirname "$0")/.."
JDRUBY_ALLOC_STATS_TOP=300 JDRUBY_TIER=0 JDRUBY_ALLOC_STATS=1 timeout 300 "$1" bench/obj1_sizes.rb 2>&1 >/dev/null |
  grep "obj1_sizes.rb:" | awk '{split($4,a,":"); l=a[2]; c[l]+=$1; b[l]+=$2} END {for (l in c) if (l>=36) printf "%s %d %d\n", l, c[l], b[l]}' | sort -n |
  while read l c b; do n=$(sed -n "${l}p" bench/obj1_sizes.rb | sed 's/m("\([^"]*\)".*/\1/'); echo "$n allocs/obj=$((c/20000)) bytes/obj=$((b/20000))"; done
