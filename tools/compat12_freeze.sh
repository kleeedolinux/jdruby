#!/usr/bin/env bash
# compat12: freeze the slot binary + lib + tools + tests + include + shim + libjdruby_aot.a
# into ~/compat12w/bin$1 (run in the slot).
N=$1
D=~/compat12w/bin$N
S=~/jdruby/compat12
rm -rf "$D"; mkdir -p "$D/tools" "$D/bench"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
if [ -d "$CARGO_TARGET_DIR/release/jdruby-ext" ]; then cp -r "$CARGO_TARGET_DIR/release/jdruby-ext" "$D/"; fi
[ -f "$CARGO_TARGET_DIR/release/libjdruby_aot.a" ] && cp "$CARGO_TARGET_DIR/release/libjdruby_aot.a" "$D/"
cp -r $S/lib "$D/lib"
cp $S/tools/*.sh $S/tools/*.py $S/tools/*.rb "$D/tools/" 2>/dev/null
cp -r $S/tools/compat9_smoke "$D/tools/" 2>/dev/null
cp -r $S/tests "$D/tests"; cp -r $S/include "$D/include"
cp -r $S/shim "$D/shim" || echo "FREEZE: shim copy failed" >&2
cp -r $S/bench/micro "$D/bench/" 2>/dev/null
md5sum "$D/jdruby"
