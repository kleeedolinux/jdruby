#!/usr/bin/env bash
# Run the GC latency benchmark for one implementation at several live-heap sizes.
#   bash bench/gc/run.sh <ruby-binary> [sizes-in-MB...]   (default: 500 2000 4000)
# Prints the benchmark's own lines, JDGC stats (JDRUBY_GC_STATS=1) and RSS.
set -u
IMPL="${1:?usage: run.sh <binary> [MB...]}"; shift
SIZES="${*:-500 2000 4000}"
DIR="$(cd "$(dirname "$0")" && pwd)"
for mb in $SIZES; do
  echo "== $IMPL LIVE_MB=$mb"
  LIVE_MB=$mb ITERS=${ITERS:-4000} JDRUBY_GC_STATS=1 /usr/bin/time -f "rss_mb=%M wall_s=%e" \
    "$IMPL" "$DIR/latency.rb" 2>&1 | sed -E 's/rss_mb=([0-9]+)/echo rss_mb=$((\1\/1024))/e'
done
