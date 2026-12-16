#!/bin/bash
# yj2: build + IC tests in tiers 0/1/2 + GC stress + switches off, vs reference ruby
cd ~/jdruby/yj2 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A9 | head -40
B=$CARGO_TARGET_DIR/release/jdruby
ls -la $B || exit 1
for t in bench/yj2_const_ic.rb bench/yj2_super_ic.rb bench/yj2_trace_raise.rb; do
  ~/jdruby/ref/bin/ruby $t > /tmp/yj2_ref.txt 2>/dev/null
  for e in "JDRUBY_TIER=0" "JDRUBY_TIER=1" "JDRUBY_TIER=2" "JDRUBY_TIER=1 JDRUBY_GC_STRESS=1" "JDRUBY_CONST_IC=0 JDRUBY_SUPER_CACHE=0 JDRUBY_TRACE_NEUTRAL=0"; do
    env $e JDRUBY_JIT_CALLS=2 $B $t > /tmp/yj2_o.txt 2>/dev/null
    cmp -s /tmp/yj2_ref.txt /tmp/yj2_o.txt && echo "$t [$e] OK" || { echo "$t [$e] DIFF"; diff /tmp/yj2_ref.txt /tmp/yj2_o.txt | cut -c1-600; }
  done
done
