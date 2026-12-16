#!/usr/bin/env bash
# compat5: gate + app_flow crash campaign with RUNS runs (default 300) on frozen dir N (detached).
#   bash tools/compat5_final2.sh N [RUNS]
N=$1; RUNS=${2:-300}
D=~/jdruby/compat5-bin$N
setsid nohup bash -c "
  bash $D/tools/compat5_gate.sh $D > $D/gate.log 2>&1
  OUT=$D/campaign JD=$D/jdruby LIBDIR=$D/lib JDRUBY_LIB=$D/lib:$HOME/jdruby/stdlib-4.0 bash $D/tools/crash_campaign.sh app_flow $RUNS 12 > $D/campaign.log 2>&1
  echo ALL_DONE >> $D/final.log
" < /dev/null > $D/final.log 2>&1 &
echo "started $D $RUNS"
