#!/usr/bin/env bash
# yj8: Rails server allocation stats by kind (not a timing measurement).
#   bash bench/yj7_alloc.sh BIN "<env>"...   ("-" = no extra env)
SLOT=~/jdruby/yj8
export YJ8_N=${YJ8_N:-1}  # fixed request count (~/yj8w/apps/*/logs/load.rb: 10 x secs iterations per client thread)
B=$1; shift
mkdir -p ~/yj8w/bin2 ~/yj8w/apps ~/yj8w/alloc
[ -d ~/yj8w/apps/jd/app ] || { mkdir -p ~/yj8w/apps/jd && cp -a ~/perf1/apps/jd/app ~/perf1/apps/jd/logs ~/yj8w/apps/jd/ && cp -a ~/perf1/apps/jd/db0 ~/yj8w/apps/jd/ 2>/dev/null; }
cp "$B" ~/yj8w/bin2/jdruby
for cfg in "$@"; do
  e=$cfg; [ "$e" = - ] && e=""
  P=$((9300 + RANDOM % 200))
  r=$(timeout 1200 env W=$HOME/yj8w/apps/jd $e JDRUBY_ALLOC_STATS=1 JDRUBY_STACK_PROC_STATS=1 JD=$HOME/yj8w/bin2/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/yj8w/alloc bash $SLOT/bench/rails/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[$cfg] $r"
  grep -a -iE '^ *(env|proc)\b|kind.*(Env|Proc)|\bEnv\b|\bProc\b' ~/yj8w/alloc/server.log | head -8
  [ -n "${KINDS:-}" ] && grep -a -E '^  [A-Z][A-Za-z]+ +[0-9]+ +[0-9]+ ' ~/yj8w/alloc/server.log | sort -k2 -n -r | head -14
  [ -n "${SITES:-}" ] && grep -a -E '^ *[0-9]+ +[0-9]+ .*:[0-9]+' ~/yj8w/alloc/server.log | sort -k1 -n -r | head -${SITES}
  grep -a '^\[stack_proc\]' ~/yj8w/alloc/server.log | tail -1 | cut -c1-300
  grep -a '^\[stack_env\]' ~/yj8w/alloc/server.log | tail -1
done
