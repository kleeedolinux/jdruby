#!/usr/bin/env bash
# yj5: block tests (yj4 + yj5) vs CRuby, tiers 0/1/2 x modes. Prints one line per run.
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/yj5 || exit 1
for t in bench/yj4_blocks_test.rb bench/yj5_blocks_test.rb; do
  ~/jdruby/ref/bin/ruby $t > /tmp/yj5_ref_$$.txt 2>&1
  for m in "JDRUBY_STACK_PROC=0" "JDRUBY_STACK_PROC=1" "JDRUBY_STACK_PROC=1 JDRUBY_STACK_PROC_CHECK=1 JDRUBY_STACK_PROC_STATS=1" "JDRUBY_STACK_PROC=1 JDRUBY_STACK_PROC_CHECK=1 JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1"; do
    for tier in 0 1 2; do
      env $m JDRUBY_TIER=$tier timeout 600 $B $t > /tmp/yj5_o_$$.txt 2>/tmp/yj5_e_$$.txt; rc=$?
      d=$(diff /tmp/yj5_ref_$$.txt /tmp/yj5_o_$$.txt | wc -l)
      echo "$(basename $t) [$m] t$tier rc=$rc diff=$d $(grep -a stack_proc /tmp/yj5_e_$$.txt | cut -c1-160)"
      [ "$d" != 0 ] && [ -n "${SHOWDIFF:-}" ] && diff /tmp/yj5_ref_$$.txt /tmp/yj5_o_$$.txt | head -20 && head -c 1500 /tmp/yj5_e_$$.txt
    done
  done
done
rm -f /tmp/yj5_*_$$.txt
