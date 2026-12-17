#!/usr/bin/env bash
# compat9: does a puma server (single and cluster -w 2) exit on TERM / INT under $1?
# Prints the processes left 5 s after the signal.   bash tools/compat9_puma_term.sh <ruby> [port]
R=$1; P=${2:-29711}
S=~/compat6w/src/puma
cd $S || exit 1
W=$(mktemp -d /tmp/compat9_pt.XXXX)
printf '%s\n' 'run ->(env) { [200, {}, ["ok"]] }' > $W/config.ru
for mode in single cluster; do
  for sig in TERM INT; do
    extra=""; [ $mode = cluster ] && extra="-w 2"
    GEM_HOME=$HOME/compat9w/gems GEM_PATH=$HOME/compat9w/gems JDRUBY_LIB=$HOME/jdruby/compat9/lib:$HOME/jdruby/stdlib-4.0 \
      $R -Ilib bin/puma -b tcp://127.0.0.1:$P $extra $W/config.ru > $W/log.$mode.$sig 2>&1 &
    pid=$!
    for i in $(seq 1 100); do curl -s -m 1 http://127.0.0.1:$P/ > /dev/null && break; sleep 0.2; done
    kids=$(pgrep -P $pid | tr '\n' ' ')
    kill -$sig $pid
    sleep 5
    left=""; for k in $pid $kids; do kill -0 $k 2>/dev/null && left="$left $k"; done
    echo "$mode $sig: left [${left# }] (kids: $kids)"
    for k in $pid $kids; do kill -KILL $k 2>/dev/null; done
    P=$((P+1))
  done
done
rm -rf $W
