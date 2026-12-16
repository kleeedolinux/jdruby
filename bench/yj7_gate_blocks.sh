#!/usr/bin/env bash
# yj7: block tests vs CRuby: tiers x modes x {STACK_ENV on}. Usage: yj7_gate_blocks.sh BIN [tiers]
B=${1:?bin}; TIERS=${2:-"0 1 2"}
R=~/jdruby/ref/bin/ruby
cd "$(dirname "$0")/.."
fails=0
for t in bench/yj7_env_test.rb bench/yj7_fwd_test.rb bench/yj4_blocks_test.rb bench/yj5_blocks_test.rb bench/yj6_safety_test.rb bench/yj6_proc_call_redef.rb bench/yj6_proc_call_redef_hot.rb bench/yj8_blk_basicobject_test.rb bench/yj8_binding_svar_test.rb; do
  exp=$(timeout 300 $R $t 2>&1)
  for tier in $TIERS; do
    for mode in "" "JDRUBY_STACK_PROC_CHECK=1" "JDRUBY_STACK_PROC_CHECK=1 JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1"; do
      got=$(env JDRUBY_TIER=$tier JDRUBY_STACK_ENV=${SE:-1} $mode timeout 900 $B $t 2>&1)
      if [ "$got" != "$exp" ]; then
        fails=$((fails+1)); echo "FAIL $t tier=$tier [$mode]"; diff <(echo "$exp") <(echo "$got") | head -8
      fi
    done
  done
done
echo "yj7 block gate fails: $fails"
