#!/usr/bin/env bash
# compat3: freeze the slot binary + lib into ~/jdruby/compat3-bin$1, then run the gate, the
# app_flow crash campaign and the main + widened ruby/spec sets (tag c3$2) in the background.
# Run from the slot on the box.
N=$1; TAG=$2
D=~/jdruby/compat3-bin$N
rm -rf "$D"; mkdir -p "$D"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
cp -r ~/jdruby/compat3/lib "$D/lib"
mkdir -p "$D/tools"; cp ~/jdruby/compat3/tools/*.sh ~/jdruby/compat3/tools/*.py "$D/tools/" 2>/dev/null
cd ~/jdruby/compat3 || exit 1
setsid nohup bash -c "bash tools/compat3_gate.sh $D > $D/gate.log 2>&1; JD=$D/jdruby LIBDIR=$D/lib bash $D/tools/crash_campaign.sh app_flow 80 12 > $D/campaign.log 2>&1; SRC_BIN=$D/jdruby bash $D/tools/compat1_spec.sh $TAG > $D/spec.log 2>&1" < /dev/null > /dev/null 2>&1 &
echo "started $D $TAG"
