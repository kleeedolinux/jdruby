#!/bin/bash
# cg22: small-run wall/RSS lazy on/off, annotations lib load cost, eval yield
B=$CARGO_TARGET_DIR/release/jdruby
R=~/jdruby/ref/bin/ruby
uptime
hwm() { /usr/bin/time -f "%M" "$@" 2>&1 >/dev/null | tail -1; }
for r in 1 2 3; do
  for L in 1 0; do
    for c in "1" "require 'json'"; do
      echo "r$r lazy=$L [$c] wall=$(JDRUBY_LAZY_LOWER=$L bash tools/cg20_ab.sh $B -e "$c") maxrss_kb=$(JDRUBY_LAZY_LOWER=$L hwm $B -e "$c")"
    done
  done
done
for r in 1 2 3; do
  echo "r$r -e1 $(bash tools/cg20_ab.sh $B -e 1)  require annotations $(bash tools/cg20_ab.sh $B -e 'require "jdruby/annotations"')"
done
f=bench/gc/pending/rt18_eval_yield.rb
$R $f > /tmp/cg22_r.txt 2>&1
for t in 0 1 2; do JDRUBY_TIER=$t $B $f > /tmp/cg22_j.txt 2>&1; cmp -s /tmp/cg22_r.txt /tmp/cg22_j.txt && echo "$f tier$t same" || { echo "$f tier$t DIFF"; diff /tmp/cg22_r.txt /tmp/cg22_j.txt | head -6; }; done
uptime
