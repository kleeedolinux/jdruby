#!/usr/bin/env bash
# yj6 (from yj4_ab.sh): interleaved A/B on the quiet lane, Rails server
# req/s + objects/request, own W dirs (~/yj6w/apps/{jd,cruby}, copied once
# from ~/perf1/apps).
#   bash bench/yj6_ab.sh <rounds> "A_ENV" "B_ENV" ... ("yjit"/"cruby" select CRuby, "-" = no env)
set -u
N=$1; shift
SLOT=~/jdruby/yj6
mkdir -p ~/yj6w/bin ~/yj6w/apps
for i in jd cruby; do
  [ -d ~/yj6w/apps/$i/app ] || { mkdir -p ~/yj6w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj6w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj6w/apps/$i/ 2>/dev/null; }
done
cp "${ABBIN:-$HOME/yj6w/final/jdruby}" ~/yj6w/bin/jdruby
RUN=$SLOT/bench/rails/run.sh
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    P=$((7900 + RANDOM % 900))
    case "$cfg" in
      yjit) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj6w/apps/cruby YJIT=1 PORT=$P OUT=/tmp/yj6_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj6w/apps/cruby PORT=$P OUT=/tmp/yj6_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj6w/apps/jd $e JD=$HOME/yj6w/bin/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=/tmp/yj6_ab bash $RUN jd server 20 20 2>&1 | grep -a '^result\|gcstat')
         out="$out $(grep -a '^\[stack_proc\]' /tmp/yj6_ab/server.log 2>/dev/null | tail -1 | cut -c1-900)" ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | tr '\n' ' ' | cut -c1-1500)"
  done
done
