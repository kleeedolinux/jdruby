#!/usr/bin/env bash
# Memory/pause trade-off of the JDGC pacing knobs (run on the box):
#   bash bench/gc/sweep.sh <jdruby-binary> [live-MB...]   (default: 500 2000)
# For each JDRUBY_GC_OLD_GROWTH x JDRUBY_GC_SLICE_KB setting prints one line:
# program, knobs, peak RSS, GC p99/max pause, mutator utilisation, wall.
set -u
J="${1:?usage: sweep.sh <binary> [MB...]}"; shift
SIZES="${*:-500 2000}"
DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
GROWTHS="${GROWTHS:-150 200 300}"
SLICES="${SLICES:-128 256}"
one() { # label, command...
  local label="$1"; shift
  local out
  out=$( { /usr/bin/time -f "rss_kb=%M wall_s=%e" env JDRUBY_GC_STATS=1 "$@" >/dev/null; } 2>&1 )
  local rss=$(echo "$out" | sed -nE 's/.*rss_kb=([0-9]+).*/\1/p')
  local wall=$(echo "$out" | sed -nE 's/.*wall_s=([0-9.]+).*/\1/p')
  local all=$(echo "$out" | grep "pauses all" | sed -nE 's/.*p99=([0-9.]+ms) max=([0-9.]+ms).*/p99=\1 max=\2/p')
  local util=$(echo "$out" | sed -nE 's/.*mutator_util=([0-9.]+%).*/\1/p')
  printf "%-22s %-22s rss_mb=%-6s %s util=%s wall=%s\n" "$label" "$KNOBS" "$((rss / 1024))" "$all" "$util" "$wall"
}
for g in $GROWTHS; do
  for s in $SLICES; do
    export JDRUBY_GC_OLD_GROWTH=$g JDRUBY_GC_SLICE_KB=$s
    KNOBS="growth=$g slice_kb=$s"
    for mb in $SIZES; do
      LIVE_MB=$mb ITERS=4000 one "latency $mb MB" "$J" "$DIR/latency.rb"
    done
    one "binary_trees" "$J" "$ROOT/bench/kernels/binary_trees.rb"
    one "string_build" "$J" "$ROOT/bench/micro/string_build.rb"
  done
done
