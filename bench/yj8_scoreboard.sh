#!/usr/bin/env bash
# yj8 (copy of yj7_scoreboard.sh with own dirs ~/yj8sb, ~/yj8w/apps, ports 9300-9499): Rails scoreboard on
# the quiet lane: JDRuby vs CRuby vs CRuby+YJIT, interleaved per round.
#   bash bench/yj8_scoreboard.sh <jdruby binary> <lib dir> [rounds]
set -u
unset YJ8_N
B="$1"; LIB="$2"; N="${3:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/yj8sb/bin
pkill -f "$HOME/yj8sb/bin/jdruby" 2>/dev/null; rm -f ~/yj8sb/bin/jdruby; cp "$B" ~/yj8sb/bin/jdruby || exit 1; md5sum ~/yj8sb/bin/jdruby
for i in jd cruby; do
  [ -d ~/yj8w/apps/$i/app ] || { mkdir -p ~/yj8w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj8w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj8w/apps/$i/ 2>/dev/null; }
done
RUN=$SLOT/bench/rails/run.sh
Q() { bash "$SLOT/tools/quiet.sh" env PORT=$((9300 + RANDOM % 200)) OUT=/tmp/yj8_sb JD="$HOME/yj8sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@"; }
Q env W=$HOME/yj8w/apps/jd bash $RUN jd boot 1 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  Q env W=$HOME/yj8w/apps/jd bash $RUN jd server 20 20 2>&1 | grep -aE '^result|^gcstat' | tr '\n' ' '; echo
  Q env W=$HOME/yj8w/apps/cruby bash $RUN cruby server 20 20 2>&1 | grep -a '^result'
  Q env W=$HOME/yj8w/apps/cruby YJIT=1 bash $RUN cruby server 20 20 2>&1 | grep -a '^result'
done
uptime
