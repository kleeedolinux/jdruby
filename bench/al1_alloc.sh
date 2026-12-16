#!/usr/bin/env bash
# al1: Rails server allocation stats (copy of yj9_alloc.sh). bash bench/al1_alloc.sh BIN TAG "<env>"...  ("-" = none)
SLOT=${SLOT:-$HOME/jdruby/al1}
export YJ8_N=${YJ8_N:-1}
B=$1; TAG=$2; shift 2
mkdir -p ~/al1w/bin-$TAG ~/al1w/alloc-$TAG
APPW=${APPW:-$HOME/al1sb/app-jd}
cp "$B" ~/al1w/bin-$TAG/jdruby
cp -a $SLOT/bench/rails ~/al1w/rails-$TAG 2>/dev/null
for cfg in "$@"; do
  e=$cfg; [ "$e" = - ] && e=""
  P=$((27900 + RANDOM % 90))
  r=$(timeout 1200 env W=$APPW $e JDRUBY_ALLOC_STATS=1 JDRUBY_GC_STATS=1 JD=$HOME/al1w/bin-$TAG/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/al1w/alloc-$TAG bash ~/al1w/rails-$TAG/run.sh jd server 10 10 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[$TAG $cfg] $r"
  cp ~/al1w/alloc-$TAG/server.log ~/al1w/alloc-$TAG/server-$(echo "$cfg" | tr -c 'A-Za-z0-9' _).log
  grep -a -E '^  [A-Z][A-Za-z]+ +[0-9]+ +[0-9]+ ' ~/al1w/alloc-$TAG/server.log | sort -k2 -n -r | head -${KINDS:-40}
  grep -a -o 'JDGC: .*finalized=[0-9]*' ~/al1w/alloc-$TAG/server.log | grep -o 'alloc_objs=[0-9]*\|freed=[0-9]*\|finalized=[0-9]*' | tr '\n' ' '; echo
done
