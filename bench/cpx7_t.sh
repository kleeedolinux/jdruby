#!/bin/bash
# cpx7: tests/lang/cpx6_dup_interp.rb vs CRuby in every mode; $1 = jdruby binary
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
T=tests/lang/cpx6_dup_interp.rb
~/jdruby/ref/bin/ruby $T > /tmp/cpx7_c.txt 2>&1
run() { # name env...
  local n=$1; shift
  env "$@" timeout 60 $B $T > /tmp/cpx7_j_$n.txt 2>&1
  if cmp -s /tmp/cpx7_c.txt /tmp/cpx7_j_$n.txt; then echo "OK $n"; else echo "DIFF $n"; diff /tmp/cpx7_c.txt /tmp/cpx7_j_$n.txt | head -20; fi
}
run t0 JDRUBY_TIER=0
run t1 JDRUBY_TIER=1
run t2 JDRUBY_TIER=2
run jc2 JDRUBY_JIT_CALLS=2
run gs1 JDRUBY_GC_STRESS=1 JDRUBY_TIER=1
run gs2 JDRUBY_GC_STRESS=1 JDRUBY_TIER=2
run DUP_SKIP_ICOPY_on JDRUBY_DUP_SKIP_ICOPY=1
for s in DUP_FAST DUP_SKIP_ICOPY INTERP_DIRECT INTERP_SYM RE_FAST RE_TEST_NOREGION; do run $s JDRUBY_$s=0; done
