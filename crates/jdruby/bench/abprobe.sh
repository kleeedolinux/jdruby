#!/usr/bin/env bash
# cg17: interleaved best-of-N (tm.py) of baseline-only runs (LLVM never
# loaded) of this slot's binary vs a reference binary.
# Usage: abprobe.sh <ref-binary> <runs> <files...>   (run from the repo root)
REF=${1:?ref}; N=${2:-5}; shift 2
BL=JDRUBY_TIER_MAIN=interp,JDRUBY_JIT_CALLS=2000000000,JDRUBY_JIT_LOOPS=2000000000
uptime
for f in "$@"; do
  python3 crates/jdruby/bench/tm.py "$N" "$f" "$BL" "BIN=$REF,$BL" | tail -2 | awk -v f="$f" '{ printf "%s %s %s ms cpu %s\n", f, (NR==1 ? "new" : "ref"), $(NF-4), $(NF-1) }'
done
