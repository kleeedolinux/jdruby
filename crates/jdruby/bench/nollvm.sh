#!/usr/bin/env bash
# cg16: per bench/ program, interleaved best-of-N (tm.py) of tier settings
# and ruby --yjit, plus the peak RSS (MB) of one run of each setting.
# Usage: B=<binary> nollvm.sh [runs] [files...]
# SETS="base A=1,B=2 ..." overrides the settings (default: default tiers and
# baseline only = LLVM never loaded).
N=${1:-5}; shift
FILES=${*:-$(ls bench/micro/*.rb bench/kernels/*.rb)}
SETS=${SETS:-"base JDRUBY_TIER_MAIN=interp,JDRUBY_JIT_CALLS=2000000000,JDRUBY_JIT_LOOPS=2000000000"}
for f in $FILES; do
  echo "== $f"
  python3 crates/jdruby/bench/tm.py "$N" "$f" $SETS yjit | tail -n +2
  rss=""
  for s in $SETS; do
    e=""; [ "$s" != base ] && e=$(echo "$s" | tr , ' ')
    k=$( { env $e /usr/bin/time -f %M "$B" "$f" >/dev/null; } 2>&1 | tail -1)
    rss="$rss $((k / 1024))"
  done
  echo "rss_mb$rss"
done
