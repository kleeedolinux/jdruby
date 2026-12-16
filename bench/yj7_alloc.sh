#!/usr/bin/env bash
# yj7: Rails server allocation stats by kind (not a timing measurement).
#   bash bench/yj7_alloc.sh BIN "<env>"...   ("-" = no extra env)
SLOT=~/jdruby/yj7
B=$1; shift
mkdir -p ~/yj7w/bin2 ~/yj7w/apps ~/yj7w/alloc
[ -d ~/yj7w/apps/jd/app ] || { mkdir -p ~/yj7w/apps/jd && cp -a ~/perf1/apps/jd/app ~/perf1/apps/jd/logs ~/yj7w/apps/jd/ && cp -a ~/perf1/apps/jd/db0 ~/yj7w/apps/jd/ 2>/dev/null; }
cp "$B" ~/yj7w/bin2/jdruby
for cfg in "$@"; do
  e=$cfg; [ "$e" = - ] && e=""
  P=$((8600 + RANDOM % 300))
  r=$(timeout 1200 env W=$HOME/yj7w/apps/jd $e JDRUBY_ALLOC_STATS=1 JDRUBY_STACK_PROC_STATS=1 JD=$HOME/yj7w/bin2/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/yj7w/alloc bash $SLOT/bench/rails/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[$cfg] $r"
  grep -a -iE '^ *(env|proc)\b|kind.*(Env|Proc)|\bEnv\b|\bProc\b' ~/yj7w/alloc/server.log | head -8
  [ -n "${KINDS:-}" ] && grep -a -E '^  [A-Z][A-Za-z]+ +[0-9]+ +[0-9]+ ' ~/yj7w/alloc/server.log | sort -k2 -n -r | head -14
  [ -n "${SITES:-}" ] && grep -a -E '^ *[0-9]+ +[0-9]+ .*:[0-9]+' ~/yj7w/alloc/server.log | sort -k1 -n -r | head -${SITES}
  grep -a '^\[stack_proc\]' ~/yj7w/alloc/server.log | tail -1 | cut -c1-300
  grep -a '^\[stack_env\]' ~/yj7w/alloc/server.log | tail -1
done
