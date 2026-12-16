#!/usr/bin/env bash
# compat4: freeze the slot binary + lib + tools into ~/jdruby/compat4-bin$1, then (detached) run
# the gate and the app_flow crash campaign; with a 2nd arg TAG also the ruby/spec sets.
# Run from the slot on the box.
N=$1; TAG=$2
D=~/jdruby/compat4-bin$N
rm -rf "$D"; mkdir -p "$D"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
cp -r ~/jdruby/compat4/lib "$D/lib"
mkdir -p "$D/tools"; cp ~/jdruby/compat4/tools/*.sh ~/jdruby/compat4/tools/*.py "$D/tools/" 2>/dev/null
cp -r ~/jdruby/compat4/tests "$D/tests"; cp -r ~/jdruby/compat4/include "$D/include"; mkdir -p "$D/bench"; cp -r ~/jdruby/compat4/bench/micro "$D/bench/" 2>/dev/null
cd ~/jdruby/compat4 || exit 1
SPEC=true; [ -n "$TAG" ] && SPEC="SRC_BIN=$D/jdruby bash $D/tools/compat1_spec.sh $TAG > $D/spec.log 2>&1"
setsid nohup bash -c "bash $D/tools/compat4_gate.sh $D > $D/gate.log 2>&1; OUT=$D/campaign JD=$D/jdruby LIBDIR=$D/lib bash $D/tools/crash_campaign.sh app_flow 80 12 > $D/campaign.log 2>&1; $SPEC; echo ALL_DONE >> $D/gate.log" < /dev/null > /dev/null 2>&1 &
echo "started $D $TAG"
