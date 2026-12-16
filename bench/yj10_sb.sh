#!/usr/bin/env bash
# yj10 scoreboard: before (A) vs after (B) binary vs CRuby vs YJIT, interleaved rounds.
#   bash bench/yj10_sb.sh <A jdruby> <A lib> <B jdruby> <B lib> [rounds]
set -u
A="$1"; AL="$2"; B="$3"; BL="$4"; N="${5:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/yj10sb/a ~/yj10sb/b
rm -f ~/yj10sb/a/jdruby ~/yj10sb/b/jdruby; cp "$A" ~/yj10sb/a/jdruby; cp "$B" ~/yj10sb/b/jdruby; md5sum ~/yj10sb/a/jdruby ~/yj10sb/b/jdruby
for i in jd cruby; do [ -d ~/yj10sb/app-$i ] || cp -r ~/perf1/apps/$i ~/yj10sb/app-$i; rm -f ~/yj10sb/app-$i/app/tmp/pids/*.pid; done
cd "$SLOT" || exit 1
Q() { local i="$1" d="$2" l="$3"; shift 3; bash "$SLOT/tools/quiet.sh" env W="$HOME/yj10sb/app-$i" OUT="$HOME/yj10sb/out-$i" PORT=$((27400 + RANDOM % 100)) JD="$HOME/yj10sb/$d/jdruby" JDRUBY_LIB="$l:$HOME/jdruby/stdlib-4.0" "$@"; }
for r in $(seq 1 "$N"); do
  echo "== round $r"
  echo "-- before"; Q jd a "$AL" bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- after"; Q jd b "$BL" bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- cruby"; Q cruby a "$AL" bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'
  echo "-- yjit"; Q cruby a "$AL" env YJIT=1 bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E '^result|gcstat'
done
echo SB_DONE
