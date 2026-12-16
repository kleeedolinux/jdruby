#!/usr/bin/env bash
# yj7 (copy of yj6_scoreboard.sh with own dirs ~/yj7sb): Rails scoreboard on
# the quiet lane: JDRuby vs CRuby vs CRuby+YJIT, interleaved per round.
#   bash bench/yj7_scoreboard.sh <jdruby binary> <lib dir> [rounds]
set -u
B="$1"; LIB="$2"; N="${3:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/yj7sb/bin
pkill -f "$HOME/yj7sb/bin/jdruby" 2>/dev/null; rm -f ~/yj7sb/bin/jdruby; cp "$B" ~/yj7sb/bin/jdruby || exit 1; md5sum ~/yj7sb/bin/jdruby
for i in jd cruby; do
  [ -d ~/yj7w/apps/$i/app ] || { mkdir -p ~/yj7w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj7w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj7w/apps/$i/ 2>/dev/null; }
done
RUN=$SLOT/bench/rails/run.sh
Q() { bash "$SLOT/tools/quiet.sh" env PORT=$((8600 + RANDOM % 300)) OUT=/tmp/yj7_sb JD="$HOME/yj7sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@"; }
Q env W=$HOME/yj7w/apps/jd bash $RUN jd boot 1 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  Q env W=$HOME/yj7w/apps/jd bash $RUN jd server 20 20 2>&1 | grep -aE '^result|^gcstat' | tr '\n' ' '; echo
  Q env W=$HOME/yj7w/apps/cruby bash $RUN cruby server 20 20 2>&1 | grep -a '^result'
  Q env W=$HOME/yj7w/apps/cruby YJIT=1 bash $RUN cruby server 20 20 2>&1 | grep -a '^result'
done
uptime
