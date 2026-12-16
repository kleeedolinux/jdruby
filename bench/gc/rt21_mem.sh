#!/usr/bin/env bash
# rt21: peak RSS + GC memory stats of the four allocation benchmarks, jd vs CRuby+YJIT.
# Run on the box from the slot dir, through the quiet lane:
#   bash tools/quiet.sh bash bench/gc/rt21_mem.sh <jdruby-binary> [rounds=1] [VAR=val ...]
J="${1:?binary}"; R="${2:-1}"; shift 2 || shift $#
Y="$HOME/cmp1/ruby/bin/ruby"
for r in $(seq "$R"); do
  for b in kernels/binary_trees micro/hash_ops micro/array_ops micro/string_build; do
    o=$( { /usr/bin/time -f "MAXRSS %M KB WALL %e s" env "$@" JDRUBY_MEM_STATS=1 JDRUBY_GC_STATS=1 "$J" "bench/$b.rb" >/dev/null; } 2>&1 )
    pk=$(echo "$o" | grep MAXRSS | awk '{printf "%.0f", $2/1024}')
    wall=$(echo "$o" | grep MAXRSS | awk '{print $5}')
    y=$( { /usr/bin/time -f "MAXRSS %M" "$Y" --yjit "bench/$b.rb" >/dev/null; } 2>&1 | grep MAXRSS | awk '{printf "%.0f", $2/1024}')
    echo "== r$r $b jd_peak_mb=$pk jd_wall=$wall yjit_peak_mb=$y"
    echo "$o" | grep -E "^JDMEM|JDGC old|JDGC census|JDGC pauses young|JDGC pauses all|JDGC: " | sed 's/^/   /' | cut -c1-400
  done
done
