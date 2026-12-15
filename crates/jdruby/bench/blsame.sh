#!/usr/bin/env bash
# cg16: every bench/ program prints the same under the interpreter only and
# under baseline-only (forced from the first call / first loop back edge).
# Usage: blsame.sh <binary>
B=${1:?binary}
fail=0
for f in bench/micro/*.rb bench/kernels/*.rb; do
  a=$(JDRUBY_TIER=0 "$B" "$f" 2>&1)
  b=$(JDRUBY_BASELINE_CALLS=1 JDRUBY_BASELINE_LOOPS=1 JDRUBY_TIER_MAIN=interp JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 "$B" "$f" 2>&1)
  if [ "$a" == "$b" ]; then echo "same $f"; else echo "DIFF $f: [$a] vs [$b]"; fail=1; fi
done
exit $fail
