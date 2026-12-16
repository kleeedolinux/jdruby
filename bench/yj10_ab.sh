#!/usr/bin/env bash
# yj10: Rails lane A/B, same binary, switches only; then bench.py vs YJIT.
#   bash bench/yj10_ab.sh <frozen jdruby> <lib dir> [rounds]   (output: ~/yj10w/ab.txt)
set -u
B="$1"; LIB="$2"; N="${3:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/yj10sb/bin; rm -f ~/yj10sb/bin/jdruby; cp "$B" ~/yj10sb/bin/jdruby; md5sum ~/yj10sb/bin/jdruby
[ -d ~/yj10sb/app-jd ] || { cp -r ~/perf1/apps/jd ~/yj10sb/app-jd; rm -f ~/yj10sb/app-jd/app/tmp/pids/*.pid; }
[ -d ~/yj10sb/app-cruby ] || { cp -r ~/perf1/apps/cruby ~/yj10sb/app-cruby; rm -f ~/yj10sb/app-cruby/app/tmp/pids/*.pid; }
cd "$SLOT" || exit 1
Q() { local i="$1"; shift; bash "$SLOT/tools/quiet.sh" env W="$HOME/yj10sb/app-$i" OUT="$HOME/yj10sb/out-$i" PORT=$((27400 + RANDOM % 100)) JD="$HOME/yj10sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@"; }
Q jd bash bench/rails/run.sh jd server 5 5 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  echo "-- default"; Q jd bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- COW=0 INLINE_PAYLOAD=0"; Q jd env JDRUBY_COW=0 JDRUBY_INLINE_PAYLOAD=0 bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- yjit"; Q cruby env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'
done
if [ "${BENCH:-1}" = 1 ]; then
  echo "== bench.py"
  bash tools/quiet.sh env JDRUBY_LIB="$LIB" python3 tools/bench.py --impl jd="$HOME/yj10sb/bin/jdruby" --runs 5 2>&1 | tail -40
fi
