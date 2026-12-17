#!/usr/bin/env bash
# al3 (copy of bench/al2_ab.sh): Rails lane A/B, same binary, switches only (default vs "$OFF"), plus YJIT once per round.
#   bash bench/al3_ab.sh <frozen jdruby> <lib dir> <rounds> "<OFF env>"   (run from a frozen slot copy)
# FIXED=1: fixed request count (~/yj8w apps, YJ8_N=1: 20 s warm-up + 1200 requests, identical
# DB on every side), so objects/request compare across sides; else the scoreboard's 20+20 s.
set -u
B="$1"; LIB="$2"; N="${3:-3}"; OFF="$4"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
SB=~/al3sb${FIXED:+f}
SRC=~/perf1/apps; [ -n "${FIXED:-}" ] && { SRC=~/yj8w/apps; export YJ8_N=1; }
mkdir -p $SB/bin; rm -f $SB/bin/jdruby; cp "$B" $SB/bin/jdruby; md5sum $SB/bin/jdruby
[ -d $SB/app-jd ] || { cp -r $SRC/jd $SB/app-jd; rm -f $SB/app-jd/app/tmp/pids/*.pid; }
[ -d $SB/app-cruby ] || { cp -r $SRC/cruby $SB/app-cruby; rm -f $SB/app-cruby/app/tmp/pids/*.pid $SB/app-cruby/app/config/initializers/zz_al3_alloc.rb; }
cd "$SLOT" || exit 1
Q() { local i="$1"; shift; local q="bash $SLOT/tools/quiet.sh"; [ -n "${NOQ:-}" ] && q=""; $q env W="$SB/app-$i" OUT="$SB/out-$i" PORT=$((28900 + RANDOM % 90)) JD="$SB/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" JDRUBY_GC_STATS=1 ${YJ8_N:+YJ8_N=$YJ8_N} "$@"; }
Q jd bash bench/rails/run.sh jd server 5 5 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  echo "-- default"; Q jd bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- off: $OFF"; Q jd env $OFF bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  if [ "${YJIT:-1}" = 1 ]; then echo "-- yjit"; Q cruby env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'; fi
  if [ "${CRUBY:-0}" = 1 ]; then echo "-- cruby"; Q cruby bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'; fi
done
echo ab-done
