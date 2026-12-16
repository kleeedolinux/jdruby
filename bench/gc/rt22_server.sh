#!/usr/bin/env bash
# rt22: one Rails server run (20+20 s) with GC/memory stats (rt21_server.sh
# with rt22 dirs and the JDRUBY_ALLOC_STATS report kept).
#   bash bench/gc/rt22_server.sh <tag> <bindir-with-jdruby> [VAR=val ...]
# RT22_NOQ=1: not through the quiet lane (counts only, no timing claims).
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt22-app-$TAG"
rm -rf "$APP"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
OUT="$HOME/jdruby/rt22-out/$TAG"
rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
echo "load: $(cut -d' ' -f1-3 /proc/loadavg)"
Q="bash $(dirname "$0")/../../tools/quiet.sh"; [ -n "${RT22_NOQ:-}" ] && Q=""
$Q env "$@" W="$APP" JD="$BD/jdruby" PORT=$((20000 + RANDOM % 9000)) \
  JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 OUT="$OUT" timeout 300 bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
echo "rc=${PIPESTATUS[0]}"
L="$OUT/server.log"
grep -hE "JDGC pauses|JDGC old|JDGC: |^JDMEM" "$L" | cut -c1-600
grep -hA80 "JDGC alloc stats" "$L" > "$OUT/alloc.txt" 2>/dev/null
echo "alloc lines: $(wc -l < "$OUT/alloc.txt")"
rm -rf "$APP"
