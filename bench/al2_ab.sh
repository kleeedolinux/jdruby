#!/usr/bin/env bash
# al2 (copy of al1_ab.sh): Rails lane A/B, same binary, switches only (default vs "$OFF"), plus YJIT once per round.
#   bash bench/al1_ab.sh <frozen jdruby> <lib dir> <rounds> "<OFF env>"   (run from a frozen slot copy)
set -u
B="$1"; LIB="$2"; N="${3:-3}"; OFF="$4"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/al2sb/bin; rm -f ~/al2sb/bin/jdruby; cp "$B" ~/al2sb/bin/jdruby; md5sum ~/al2sb/bin/jdruby
[ -d ~/al2sb/app-jd ] || { cp -r ~/perf1/apps/jd ~/al2sb/app-jd; rm -f ~/al2sb/app-jd/app/tmp/pids/*.pid; }
[ -d ~/al2sb/app-cruby ] || { cp -r ~/perf1/apps/cruby ~/al2sb/app-cruby; rm -f ~/al2sb/app-cruby/app/tmp/pids/*.pid; }
cd "$SLOT" || exit 1
Q() { local i="$1"; shift; bash "$SLOT/tools/quiet.sh" env W="$HOME/al2sb/app-$i" OUT="$HOME/al2sb/out-$i" PORT=$((28100 + RANDOM % 90)) JD="$HOME/al2sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" JDRUBY_GC_STATS=1 "$@"; }
Q jd bash bench/rails/run.sh jd server 5 5 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  echo "-- default"; Q jd bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- off: $OFF"; Q jd env $OFF bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  if [ "${YJIT:-1}" = 1 ]; then echo "-- yjit"; Q cruby env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'; fi
done
echo ab-done
