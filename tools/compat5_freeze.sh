#!/usr/bin/env bash
# compat5: freeze the slot binary + lib + tools + tests into ~/jdruby/compat5-bin$1 (run in the slot).
N=$1
D=~/jdruby/compat5-bin$N
rm -rf "$D"; mkdir -p "$D/tools" "$D/bench"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
cp -r ~/jdruby/compat5/lib "$D/lib"
cp ~/jdruby/compat5/tools/*.sh ~/jdruby/compat5/tools/*.py ~/jdruby/compat5/tools/compat5_*.rb "$D/tools/" 2>/dev/null
cp -r ~/jdruby/compat5/tests "$D/tests"; cp -r ~/jdruby/compat5/include "$D/include"
# tests/lang/19_annotations load ../../../shim on CRuby (compat4 frozen copies lacked it: 5 fails)
cp -r ~/jdruby/compat5/shim "$D/shim"
cp -r ~/jdruby/compat5/bench/micro "$D/bench/" 2>/dev/null
md5sum "$D/jdruby"
