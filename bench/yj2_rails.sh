#!/bin/bash
# yj2: interleaved Rails server rounds: A (env $A) / B (env $B_ENV) / cruby+yjit. arg1 = rounds
cd ~/jdruby/yj2 || exit 1
N=${1:-3}
A=${A:-JDRUBY_TRACE_NEUTRAL=0}; BE=${B_ENV:-JDRUBY_X=1}
mkdir -p ~/yj2/bin; cp $CARGO_TARGET_DIR/release/jdruby ~/yj2/bin/jdruby
export JD=~/yj2/bin/jdruby JDRUBY_LIB=~/jdruby/yj2/lib:$HOME/jdruby/stdlib-4.0
[ -d ~/yj2/cruby/app ] || { PORT=3872 timeout 2400 bash bench/rails/setup.sh cruby ~/yj2/cruby > ~/yj2/setup_cr.log 2>&1; echo "cruby setup rc=$? $(grep fails: ~/yj2/setup_cr.log)"; }
for r in $(seq 1 $N); do
  echo "== round $r load $(cut -d' ' -f1 /proc/loadavg)"
  env $A W=~/yj2/jd OUT=~/yj2/runs/a$r PORT=3881 JDRUBY_MEM_STATS=1 JDRUBY_TIERSTATS=0 bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E "^result.*req" | sed "s/^/A[$A] /"
  grep "^tierstats:" ~/yj2/runs/a$r/server.log | cut -c1-200
  env $BE W=~/yj2/jd OUT=~/yj2/runs/b$r PORT=3882 JDRUBY_MEM_STATS=1 JDRUBY_TIERSTATS=0 bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E "^result.*req" | sed "s/^/B[$BE] /"
  grep "^tierstats:" ~/yj2/runs/b$r/server.log | cut -c1-200
  W=~/yj2/cruby OUT=~/yj2/runs/yj$r PORT=3883 YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E "^result.*req" | sed 's/^/yjit /'
done
