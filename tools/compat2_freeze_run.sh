#!/usr/bin/env bash
# compat2: freeze the slot binary + lib into ~/jdruby/compat2-bin$1, then run the gate and
# the main + widened ruby/spec sets (tag c2$2) in the background. Run from the slot on the box.
N=$1; TAG=$2
D=~/jdruby/compat2-bin$N
rm -rf "$D"; mkdir -p "$D"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/jdruby"
cp -r ~/jdruby/compat2/lib "$D/lib"
cd ~/jdruby/compat2 || exit 1
setsid nohup bash -c "bash tools/compat2_gate.sh $D > $D/gate.log 2>&1; JD=$D/jdruby bash tools/crash_campaign.sh app_flow 80 12 > $D/campaign.log 2>&1; SRC_BIN=$D/jdruby bash tools/compat1_spec.sh $TAG > $D/spec.log 2>&1" < /dev/null > /dev/null 2>&1 &
echo "started $D $TAG"
