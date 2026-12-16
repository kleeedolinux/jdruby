#!/usr/bin/env bash
# cg28 copy of tools/main_scoreboard.sh with its own binary dir (~/cg28sb/sb)
# and its own app copies: JDRuby vs CRuby vs CRuby+YJIT on the quiet lane.
#   bash tools/cg28_scoreboard.sh <jdruby binary> <lib dir> [rounds]
set -u
B="$1"; LIB="$2"; N="${3:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/perf1/bench/rails ~/cg28sb/sb/bin
cp "$SLOT"/bench/rails/* ~/perf1/bench/rails/
rm -f ~/cg28sb/sb/bin/jdruby; cp "$B" ~/cg28sb/sb/bin/jdruby || exit 1; md5sum ~/cg28sb/sb/bin/jdruby
for impl in jd cruby; do
  [ -d ~/cg28sb/sb/app-$impl ] || { cp -r ~/perf1/apps/$impl ~/cg28sb/sb/app-$impl; rm -f ~/cg28sb/sb/app-$impl/app/tmp/pids/*.pid; }
done
cd ~/perf1 || exit 1
Q() { local i="$1"; shift; bash "$SLOT/tools/quiet.sh" env W="$HOME/cg28sb/sb/app-$i" OUT="$HOME/cg28sb/sb/out-$i" PORT=$((26800 + RANDOM % 100)) JD="$HOME/cg28sb/sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@"; }
# warm the caches once (not measured)
Q jd bash bench/rails/run.sh jd boot 1 >/dev/null 2>&1
Q jd bash bench/rails/run.sh jd test >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  Q jd bash bench/rails/run.sh jd boot 3 2>&1 | grep '^result'
  Q cruby bash bench/rails/run.sh cruby boot 3 2>&1 | grep '^result' | tail -1
  Q jd bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  Q cruby bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'
  Q cruby env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'
  Q jd bash bench/rails/run.sh jd test 2>&1 | grep '^result'
  Q cruby bash bench/rails/run.sh cruby test 2>&1 | grep '^result'
done
uptime
