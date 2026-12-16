#!/usr/bin/env bash
# yj6: Rails server allocation stats by kind (not a timing measurement).
#   bash bench/yj6_alloc.sh "<env>"...   (binary ~/yj6w/final/jdruby)
SLOT=~/jdruby/yj6
mkdir -p ~/yj6w/bin2 ~/yj6w/apps ~/yj6w/alloc
[ -d ~/yj6w/apps/jd/app ] || { mkdir -p ~/yj6w/apps/jd && cp -a ~/perf1/apps/jd/app ~/perf1/apps/jd/logs ~/yj6w/apps/jd/ && cp -a ~/perf1/apps/jd/db0 ~/yj6w/apps/jd/ 2>/dev/null; }
cp ~/yj6w/final/jdruby ~/yj6w/bin2/jdruby
for cfg in "$@"; do
  e=$cfg; [ "$e" = - ] && e=""
  P=$((7900 + RANDOM % 900))
  r=$(timeout 1200 env W=$HOME/yj6w/apps/jd $e JDRUBY_ALLOC_STATS=1 JDRUBY_STACK_PROC_STATS=1 JD=$HOME/yj6w/bin2/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/yj6w/alloc bash $SLOT/bench/rails/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[$cfg] $r"
  grep -a -iE '^ *(env|proc)\b|kind.*(Env|Proc)|\bEnv\b|\bProc\b' ~/yj6w/alloc/server.log | head -8
  grep -a '^\[stack_proc\]' ~/yj6w/alloc/server.log | tail -1 | cut -c1-200
done
