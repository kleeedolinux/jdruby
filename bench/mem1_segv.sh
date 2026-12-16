#!/usr/bin/env bash
# mem1: is the rails generate SIGSEGV related to the compile server / cache?
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A12
B=$CARGO_TARGET_DIR/release/jdruby
cargo test --release -p jdruby-codegen 2>&1 | grep -E "link_and_call|test result|panicked" | head -3
ROOT=$PWD
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN=$(mktemp -d); ln -sf $B $BIN/jdruby; export PATH="$BIN:$PATH"
cd ~/jdruby/mem1-rails/app || exit 1
uptime
for mode in "X=1" "JDRUBY_JIT_CACHE=0" "JDRUBY_JIT_SERVER=0"; do
  bad=0
  for i in $(seq 1 12); do
    env $mode timeout 300 jdruby bin/rails generate scaffold Zq$i name:string >/tmp/mem1_g.log 2>&1; rc=$?
    [ $rc -ne 0 ] && { bad=$((bad+1)); echo "  $mode run $i rc=$rc"; tail -3 /tmp/mem1_g.log; }
    env $mode timeout 300 jdruby bin/rails destroy scaffold Zq$i >/dev/null 2>&1
  done
  echo "$mode: $bad/12 failed"
done
uptime
ls ~/.cache/jdruby-jit | wc -l
