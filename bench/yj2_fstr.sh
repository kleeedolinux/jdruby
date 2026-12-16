#!/bin/bash
cd ~/jdruby/yj2 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
for r in 1 2 3; do
for e in "JDRUBY_X=1" "JDRUBY_CONST_IC=0" "JDRUBY_SUPER_CACHE=0" "JDRUBY_TRACE_NEUTRAL=0"; do
  s=$(date +%s.%N); env $e $B bench/annot/fstr_plain.rb > /dev/null; echo "$e $(echo "$(date +%s.%N) - $s" | bc)"
done; done
