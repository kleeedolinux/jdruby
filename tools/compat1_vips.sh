#!/usr/bin/env bash
# compat1: run a ruby file with the Rails gem home under jdruby (slot build) and CRuby 4.0.9 (~/cmp1)
F=$1
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout 120 ~/cmp1/ruby/bin/ruby "$F" > /tmp/c1v_r.txt 2>&1
GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0 timeout 120 "$B" "$F" > /tmp/c1v_j.txt 2>&1
if cmp -s /tmp/c1v_r.txt /tmp/c1v_j.txt; then echo "SAME $F"; else echo "DIFF $F"; diff /tmp/c1v_r.txt /tmp/c1v_j.txt | head -${N:-20}; fi
