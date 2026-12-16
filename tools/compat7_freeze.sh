#!/usr/bin/env bash
# compat7: freeze the slot binary + lib + tools + tests + include + shim into ~/compat7w/bin$1 (run in the slot).
N=$1
D=~/compat7w/bin$N
S=~/jdruby/compat7
rm -rf "$D"; mkdir -p "$D/tools" "$D/bench"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
cp -r $S/lib "$D/lib"
cp $S/tools/*.sh $S/tools/*.py $S/tools/*.rb "$D/tools/" 2>/dev/null
cp -r $S/tests "$D/tests"; cp -r $S/include "$D/include"; cp -r $S/shim "$D/shim"
cp -r $S/bench/micro "$D/bench/" 2>/dev/null
md5sum "$D/jdruby"
