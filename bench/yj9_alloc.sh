#!/usr/bin/env bash
# yj9: Rails server allocation stats by kind (not a timing measurement; copy of yj8_alloc.sh).
#   bash bench/yj9_alloc.sh BIN TAG "<env>"...   ("-" = no extra env)
SLOT=~/jdruby/yj9
export YJ8_N=${YJ8_N:-1}
B=$1; TAG=$2; shift 2
mkdir -p ~/yj9w/bin-$TAG ~/yj9w/alloc-$TAG
[ -d ~/yj9w/apps/jd/app ] || { mkdir -p ~/yj9w/apps && cp -a ~/yj8w/apps/jd ~/yj9w/apps/; }
cp "$B" ~/yj9w/bin-$TAG/jdruby
for cfg in "$@"; do
  e=$cfg; [ "$e" = - ] && e=""
  P=$((9600 + RANDOM % 200))
  r=$(timeout 1200 env W=$HOME/yj9w/apps/jd $e JDRUBY_ALLOC_STATS=1 JDRUBY_GC_STATS=1 JD=$HOME/yj9w/bin-$TAG/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/yj9w/alloc-$TAG bash $SLOT/bench/rails/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[$TAG $cfg] $r"
  grep -a -E '^  [A-Z][A-Za-z]+ +[0-9]+ +[0-9]+ ' ~/yj9w/alloc-$TAG/server.log | sort -k2 -n -r | head -${KINDS:-40}
  grep -a -o 'JDGC: .*finalized=[0-9]*' ~/yj9w/alloc-$TAG/server.log | grep -o 'alloc_objs=[0-9]*\|freed=[0-9]*\|finalized=[0-9]*' | tr '\n' ' '; echo
done
