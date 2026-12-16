#!/usr/bin/env bash
# cg9: correctness matrix for ADR-0003 work. Usage: matrix.sh <binary>
B=${1:?binary}
LOW="JDRUBY_JIT_SYNC=1 JDRUBY_JIT_CALLS=2 JDRUBY_JIT_LOOPS=20"
run() {
  local name=$1; shift
  local r
  r=$(env "$@" python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | tail -3 | tr '\n' ' ')
  echo "$name: $r"
}
for t in 0 1 2; do run "tier$t" JDRUBY_TIER=$t; done
# cg15: baseline tier forced on every function from its first call
run "baseline only calls=1" JDRUBY_TIER=1 JDRUBY_BASELINE=1 JDRUBY_BASELINE_CALLS=1 JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp
run "baseline only calls=1 loops=1" JDRUBY_TIER=1 JDRUBY_BASELINE=1 JDRUBY_BASELINE_CALLS=1 JDRUBY_BASELINE_LOOPS=1 JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp
run "baseline calls=1 low interp-main" JDRUBY_TIER=1 JDRUBY_BASELINE=1 JDRUBY_BASELINE_CALLS=1 JDRUBY_TIER_MAIN=interp $LOW
run "baseline calls=1 deopt every=2 low" JDRUBY_TIER=1 JDRUBY_BASELINE=1 JDRUBY_BASELINE_CALLS=1 JDRUBY_DEOPT=1 JDRUBY_DEOPT_EVERY=2 JDRUBY_TIER_MAIN=interp $LOW
run "tier1 low interp-main (OSR)" JDRUBY_TIER=1 JDRUBY_TIER_MAIN=interp $LOW
run "tier1 low eager" JDRUBY_TIER=1 JDRUBY_TIER_MAIN=eager $LOW
run "tier1 deopt" JDRUBY_TIER=1 JDRUBY_DEOPT=1
run "tier1 deopt interp-main" JDRUBY_TIER=1 JDRUBY_DEOPT=1 JDRUBY_TIER_MAIN=interp
for n in 1 2 7 100; do
  run "deopt every=$n low" JDRUBY_TIER=1 JDRUBY_DEOPT=1 JDRUBY_DEOPT_EVERY=$n $LOW
  run "deopt every=$n low interp-main" JDRUBY_TIER=1 JDRUBY_DEOPT=1 JDRUBY_DEOPT_EVERY=$n JDRUBY_TIER_MAIN=interp $LOW
done
# cg18: threads / fibers / fork (files matching thread|fiber|fork) under forced
# baseline (also loop entry), with the run-once HIR release (opt-in) and with
# the default ops freeing, each run 3 times (races)
runf() {
  local name=$1; shift
  local r f
  for f in thread fiber fork; do
    for k in 1 2 3; do
      r=$(env "$@" python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --filter "$f" 2>&1 | tail -1 | tr '\n' ' ')
      echo "$name [$f #$k]: $r"
    done
  done
}
runf "thr baseline calls=1 loops=1" JDRUBY_TIER=1 JDRUBY_BASELINE=1 JDRUBY_BASELINE_CALLS=1 JDRUBY_BASELINE_LOOPS=1 JDRUBY_JIT_CALLS=2000000000 JDRUBY_JIT_LOOPS=2000000000 JDRUBY_TIER_MAIN=interp
runf "thr baseline calls=2 release-hir" JDRUBY_TIER=1 JDRUBY_BASELINE_CALLS=2 JDRUBY_RELEASE_HIR=1 JDRUBY_TIER_MAIN=interp
runf "thr default low" $LOW
