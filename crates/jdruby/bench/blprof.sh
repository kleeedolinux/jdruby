#!/usr/bin/env bash
# cg16: per benchmark, the ops that baseline code runs through `bl_op`
# (LLVM off). Usage: blprof.sh <binary> [files...]
B=${1:?binary}; shift
FILES=${*:-$(ls bench/micro/*.rb bench/kernels/*.rb)}
for f in $FILES; do
  echo "== $f"
  JDRUBY_BLPROF=1 JDRUBY_TIER_MAIN=interp JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 \
    "$B" "$f" 2>&1 >/dev/null | grep blprof | head -${TOP:-8}
done
