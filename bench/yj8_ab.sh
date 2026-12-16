#!/usr/bin/env bash
# yj8 (copy of yj7_ab.sh; own dirs ~/yj8w, ports 9300-9499, LIB=<lib dir> default slot lib): interleaved A/B on the quiet lane, Rails server
# req/s + gcstat (objects/request, GC time per window), own dirs ~/yj8w.
#   ABBIN=<bin> bash bench/yj8_ab.sh <rounds> "A_ENV" "B_ENV" ... ("yjit"/"cruby" select CRuby, "-" = no env)
set -u
N=$1; shift
SLOT=~/jdruby/yj8
LIB=${LIB:-$SLOT/lib}
unset YJ8_N
mkdir -p ~/yj8w/abbin ~/yj8w/apps
for i in jd cruby; do
  [ -d ~/yj8w/apps/$i/app ] || { mkdir -p ~/yj8w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj8w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj8w/apps/$i/ 2>/dev/null; }
done
cp "${ABBIN:?ABBIN}" ~/yj8w/abbin/jdruby
RUN=$SLOT/bench/rails/run.sh
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    P=$((9300 + RANDOM % 200))
    case "$cfg" in
      yjit) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj8w/apps/cruby YJIT=1 PORT=$P OUT=/tmp/yj8_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj8w/apps/cruby PORT=$P OUT=/tmp/yj8_ab bash $RUN cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(timeout 1200 bash $SLOT/tools/quiet.sh env W=$HOME/yj8w/apps/jd $e JD=$HOME/yj8w/abbin/jdruby JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=/tmp/yj8_ab bash $RUN jd server 20 20 2>&1 | grep -a '^result\|gcstat') ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | tr '\n' ' ' | cut -c1-900)"
  done
done
uptime
