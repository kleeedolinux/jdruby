#!/usr/bin/env bash
# yj7 (copy of yj6_ab.sh): interleaved A/B on the quiet lane, Rails server
# req/s + gcstat (objects/request, GC time per window), own dirs ~/yj7w.
#   ABBIN=<bin> bash bench/yj7_ab.sh <rounds> "A_ENV" "B_ENV" ... ("yjit"/"cruby" select CRuby, "-" = no env)
set -u
N=$1; shift
SLOT=~/jdruby/yj7
mkdir -p ~/yj7w/bin ~/yj7w/apps
for i in jd cruby; do
  [ -d ~/yj7w/apps/$i/app ] || { mkdir -p ~/yj7w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj7w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj7w/apps/$i/ 2>/dev/null; }
done
cp "${ABBIN:?ABBIN}" ~/yj7w/bin/jdruby
RUN=$SLOT/bench/rails/run.sh
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    P=$((8600 + RANDOM % 300))
    case "$cfg" in
      yjit) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj7w/apps/cruby YJIT=1 PORT=$P OUT=/tmp/yj7_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj7w/apps/cruby PORT=$P OUT=/tmp/yj7_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj7w/apps/jd $e JD=$HOME/yj7w/bin/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=/tmp/yj7_ab bash $RUN jd server 20 20 2>&1 | grep -a '^result\|gcstat') ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | tr '\n' ' ' | cut -c1-900)"
  done
done
uptime
