#!/usr/bin/env bash
# rt21: one Rails server run (20+20 s) through the quiet lane with GC/memory stats.
#   bash bench/gc/rt21_server.sh <tag> <bindir-with-jdruby> [VAR=val ...]
# Prints the result/gcstat lines, the JDGC summary lines and the JDMEM line.
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt21-app-$TAG"
rm -rf "$APP"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
OUT="$HOME/jdruby/rt21-out/$TAG"
rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
echo "load: $(cut -d' ' -f1-3 /proc/loadavg)"
Q="bash $(dirname "$0")/../../tools/quiet.sh"; [ -n "${RT21_NOQ:-}" ] && Q=""
$Q env "$@" W="$APP" JD="$BD/jdruby" PORT=$((20000 + RANDOM % 9000)) \
  JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 OUT="$OUT" timeout 300 bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
echo "rc=${PIPESTATUS[0]}"
L="$OUT/server.log"
grep -hE "JDGC pauses|JDGC old|JDGC census|JDGC memlog_sum|^JDMEM|JDGC: " "$L" | cut -c1-600
grep -h "JDGC memlog" "$L" | grep -v memlog_sum > "$OUT/memlog.txt" 2>/dev/null
echo "memlog lines: $(wc -l < "$OUT/memlog.txt")"
rm -rf "$APP"
