#!/usr/bin/env bash
# yj6: one Rails server run with stack-proc stats + blkesc reasons (not a measurement).
#   bash bench/yj6_why.sh [extra env...]   -> ~/yj6w/why/{server.log,top.txt}
SLOT=~/jdruby/yj6
mkdir -p ~/yj6w/bin ~/yj6w/apps ~/yj6w/why
[ -d ~/yj6w/apps/jd/app ] || { mkdir -p ~/yj6w/apps/jd && cp -a ~/perf1/apps/jd/app ~/perf1/apps/jd/logs ~/yj6w/apps/jd/ && cp -a ~/perf1/apps/jd/db0 ~/yj6w/apps/jd/ 2>/dev/null; }
cp "$CARGO_TARGET_DIR/release/jdruby" ~/yj6w/bin/jdruby
P=$((7900 + RANDOM % 900))
timeout 1200 env W=$HOME/yj6w/apps/jd JDRUBY_STACK_PROC=1 JDRUBY_STACK_PROC_STATS=1 JDRUBY_BLKESC_WHY=1 "$@" JD=$HOME/yj6w/bin/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/yj6w/why bash $SLOT/bench/rails/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat'
grep -a '^\[stack_proc\]' ~/yj6w/why/server.log | tail -1 | tr '(' '\n' | head -30
for n in iterate_guarding_exceptions compute_if_absent debug render fetch_value; do grep -a "^\[blkesc\].* $n:" ~/yj6w/why/server.log | sort | uniq -c | head -5; done
