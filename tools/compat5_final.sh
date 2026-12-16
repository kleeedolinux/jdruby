#!/usr/bin/env bash
# compat5: final verification of a frozen dir made by tools/compat5_freeze.sh N (run from the slot):
# gate, app_flow crash campaign (80 runs, 12 parallel), then ruby/spec main + widened (TAG).
# Everything detached; logs in the frozen dir; "ALL_DONE" at the end of $D/final.log.
#   bash tools/compat5_final.sh N TAG
N=$1; TAG=$2
D=~/jdruby/compat5-bin$N
setsid nohup bash -c "
  bash $D/tools/compat5_gate.sh $D > $D/gate.log 2>&1
  OUT=$D/campaign JD=$D/jdruby LIBDIR=$D/lib JDRUBY_LIB=$D/lib:$HOME/jdruby/stdlib-4.0 bash $D/tools/crash_campaign.sh app_flow 80 12 > $D/campaign.log 2>&1
  cd ~/jdruby/compat5 && SRC_BIN=$D/jdruby bash $D/tools/compat1_spec.sh $TAG > $D/spec.log 2>&1
  echo ALL_DONE >> $D/final.log
" < /dev/null > $D/final.log 2>&1 &
echo "started $D $TAG"
