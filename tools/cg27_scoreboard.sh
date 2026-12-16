#!/usr/bin/env bash
# cg27 copy (own dir ~/cg27sb). Rails scoreboard on the quiet lane: JDRuby vs CRuby vs CRuby+YJIT.
#   bash tools/main_scoreboard.sh <jdruby binary> <lib dir> [rounds]
# Run on the box from a slot checkout. Needs bench/rails apps set up
# (bench/rails/setup.sh jd|cruby) under ~/perf1.
set -u
B="$1"; LIB="$2"; N="${3:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/perf1/bench/rails ~/cg27sb/bin
cp "$SLOT"/bench/rails/* ~/perf1/bench/rails/
pkill -f "$HOME/cg27sb/bin/jdruby" 2>/dev/null; rm -f ~/cg27sb/bin/jdruby; cp "$B" ~/cg27sb/bin/jdruby || exit 1; md5sum ~/cg27sb/bin/jdruby
cd ~/perf1 || exit 1
Q() { bash "$SLOT/tools/quiet.sh" env JD="$HOME/cg27sb/bin/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@"; }
# warm the caches once (not measured)
Q bash bench/rails/run.sh jd boot 1 >/dev/null 2>&1
for r in $(seq 1 "$N"); do
  echo "== round $r"
  Q bash bench/rails/run.sh jd boot 3 2>&1 | grep '^result'
  Q bash bench/rails/run.sh cruby boot 3 2>&1 | grep '^result' | tail -1
  Q bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|^gcstat'
  Q bash bench/rails/run.sh cruby server 20 20 2>&1 | grep '^result'
  Q env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep '^result'
  Q bash bench/rails/run.sh jd test 2>&1 | grep '^result'
  Q bash bench/rails/run.sh cruby test 2>&1 | grep '^result'
done
uptime
