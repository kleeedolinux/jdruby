#!/usr/bin/env bash
# al3: lane A/B on a frozen gate copy: time-based (scoreboard) rounds, then fixed-count rounds with CRuby.
#   bash bench/al3_abrun.sh FRZ_DIR ROUNDS "<OFF env>"
F=$1; N=${2:-3}; OFF=$3
cd $F || exit 1
echo "=== time-based 20+20 s"
bash bench/al3_ab.sh $F/jdruby $F/lib $N "$OFF"
echo "=== fixed count (YJ8_N=1: 20 s warm-up iterations + 1200 requests)"
FIXED=1 CRUBY=1 bash bench/al3_ab.sh $F/jdruby $F/lib ${NF:-2} "$OFF"
echo ABRUN_DONE
