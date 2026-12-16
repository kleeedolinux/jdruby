#!/bin/bash
# cg22: loop rails generate scaffold, lazy on/off, count SIGSEGVs; first crash under gdb
cd ~/jdruby/cg22
B=$CARGO_TARGET_DIR/release/jdruby
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"; export PATH="$BIN:$PATH"
cd $HOME/jdruby/cg22-rails/app
for L in 1 0; do
  c=0
  for i in $(seq ${N:-8}); do
    JDRUBY_LAZY_LOWER=$L timeout 300 jdruby bin/rails generate scaffold Cgz$i title:string > /tmp/cg22_scaf_$L_$i.log 2>&1 < /dev/null
    rc=$?
    [ $rc -ne 0 ] && { c=$((c+1)); echo "lazy=$L i=$i rc=$rc"; tail -3 /tmp/cg22_scaf_$L_$i.log; }
    JDRUBY_LAZY_LOWER=$L timeout 300 jdruby bin/rails destroy scaffold Cgz$i > /dev/null 2>&1 < /dev/null
  done
  echo "lazy=$L failures $c of ${N:-8}"
done
