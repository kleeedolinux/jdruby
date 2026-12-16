#!/bin/bash
# yj2: rebuild app if needed, run one server with JDRUBY_TIERLOG and summarize
cd ~/jdruby/yj2 || exit 1
mkdir -p ~/yj2/bin; cp $CARGO_TARGET_DIR/release/jdruby ~/yj2/bin/jdruby
export JD=~/yj2/bin/jdruby JDRUBY_LIB=~/jdruby/yj2/lib:$HOME/jdruby/stdlib-4.0
[ -d ~/yj2/jd/app ] || { PORT=3871 timeout 2400 bash bench/rails/setup.sh jd ~/yj2/jd > ~/yj2/setup_jd.log 2>&1; echo "setup rc=$? $(grep fails: ~/yj2/setup_jd.log)"; }
W=~/yj2/jd OUT=~/yj2/runs/tier PORT=3885 JDRUBY_TIERLOG=1 JDRUBY_MEM_STATS=1 JDRUBY_TIERSTATS=50 ${EXTRA:-} bash bench/rails/run.sh jd server 20 20 2>&1 | grep "^result.*req"
L=~/yj2/runs/tier/server.log
echo "compiled: $(grep -c 'jdruby tier: compiled' $L) failed: $(grep -c 'compile of' $L)"
grep "jdruby tier" $L | head -30
grep "^tierstats" $L | head -55
grep "compile of" $L | sed 's/.*failed: //' | cut -c1-80 | sort | uniq -c | sort -rn | head
