#!/usr/bin/env bash
# yj6 final measurements on the lane (binary ~/yj6w/final/jdruby).
B=$HOME/yj6w/final/jdruby
cd ~/jdruby/yj6 || exit 1
echo "== bench.py"
timeout 7200 bash tools/quiet.sh python3 tools/bench.py --impl jd=$B --runs 5 2>&1 | tail -60
echo "== scoreboard"
timeout 7200 bash bench/yj6_scoreboard.sh $B $HOME/jdruby/yj6/lib 3 2>&1
echo "== ab (off / lazy off / default)"
bash bench/yj6_ab.sh 3 "JDRUBY_STACK_PROC=0" "JDRUBY_LAZY_BLK_ENV=0" "-" 2>&1 | cut -c1-700
echo MEAS_DONE
