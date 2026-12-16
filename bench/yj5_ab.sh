#!/usr/bin/env bash
# yj5 (from yj4_ab.sh): interleaved A/B on the quiet lane, Rails server
# req/s + objects/request, own W dirs (~/yj5w/apps/{jd,cruby}, copied once
# from ~/perf1/apps).
#   bash bench/yj5_ab.sh <rounds> "A_ENV" "B_ENV" ... ("yjit"/"cruby" select CRuby, "-" = no env)
set -u
N=$1; shift
SLOT=~/jdruby/yj5
mkdir -p ~/yj5w/bin ~/yj5w/apps
for i in jd cruby; do
  [ -d ~/yj5w/apps/$i/app ] || { mkdir -p ~/yj5w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj5w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj5w/apps/$i/ 2>/dev/null; }
done
cp "$CARGO_TARGET_DIR/release/jdruby" ~/yj5w/bin/jdruby
RUN=$SLOT/bench/rails/run.sh
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    P=$((6100 + RANDOM % 800))
    case "$cfg" in
      yjit) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj5w/apps/cruby YJIT=1 PORT=$P OUT=/tmp/yj5_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj5w/apps/cruby PORT=$P OUT=/tmp/yj5_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj5w/apps/jd $e JD=$HOME/yj5w/bin/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=/tmp/yj5_ab bash $RUN jd server 20 20 2>&1 | grep -a '^result\|gcstat')
         out="$out $(grep -a '^\[stack_proc\]' /tmp/yj5_ab/server.log 2>/dev/null | tail -1 | cut -c1-900)" ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | tr '\n' ' ' | cut -c1-1500)"
  done
done
