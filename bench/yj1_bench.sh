#!/usr/bin/env bash
# yj1: bench table, default tiers and baseline-only (LLVM tier thresholds
# raised out of reach, main script interpreted), BBV off/on, vs YJIT (box only)
B=$CARGO_TARGET_DIR/release/jdruby
uptime
python3 tools/bench.py --no-defaults --runs 5 --timeout 300 \
  --impl "jd=env JDRUBY_BBV=0 $B" --impl "jdbbv=env JDRUBY_BBV=1 $B" \
  --impl "bl=env JDRUBY_BBV=0 JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp $B" \
  --impl "blbbv=env JDRUBY_BBV=1 JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp $B" \
  --impl "cyjit=$HOME/cmp1/ruby/bin/ruby --yjit" "$@" 2>&1
uptime
