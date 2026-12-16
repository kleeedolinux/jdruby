#!/usr/bin/env bash
# yj9: run test files on CRuby and jdruby tiers 0/1/2 (plain and GC stress), diff.
# usage: bench/yj9_t.sh <jdruby-binary> <test.rb>...
B=$1; shift
R=~/jdruby/ref/bin/ruby
for f in "$@"; do
  exp=$(timeout 120 $R "$f" 2>&1)
  for t in 0 1 2; do
    for mode in plain stress; do
      if [ $mode = stress ]; then
        got=$(JDRUBY_TIER=$t JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 timeout 300 $B "$f" 2>&1)
      else
        got=$(JDRUBY_TIER=$t timeout 120 $B "$f" 2>&1)
      fi
      if [ "$exp" == "$got" ]; then echo "OK   $f t$t $mode"; else echo "FAIL $f t$t $mode"; diff <(echo "$exp") <(echo "$got") | head -10; fi
    done
  done
done
