#!/usr/bin/env bash
# rt24: one Rails server run (20+20 s) through the quiet lane with GC/memory
# stats (rt21_server.sh with rt24's port block 23000-23999, own dirs, and the
# concurrent-marking census line).
#   bash bench/gc/rt24_server.sh <tag> <bindir-with-jdruby> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt24-app-$TAG"
rm -rf "$APP"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
OUT="$HOME/jdruby/rt24-out/$TAG"
rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
echo "load: $(cut -d' ' -f1-3 /proc/loadavg)"
Q="bash $(dirname "$0")/../../tools/quiet.sh"; [ -n "${RT23_NOQ:-}" ] && Q=""
$Q env "$@" W="$APP" JD="$BD/jdruby" PORT=$((24000 + RANDOM % 1000)) \
  JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 OUT="$OUT" timeout 300 bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
echo "rc=${PIPESTATUS[0]}"
L="$OUT/server.log"
grep -hE "JDGC phases|JDGC wall|JDGC pauses|JDGC old|JDGC concurrent|JDGC census|JDGC memlog_sum|^JDMEM|JDGC: |JDGC verify|panicked|SEGV|Segmentation" "$L" | cut -c1-600
grep -h "JDGC memlog" "$L" | grep -v memlog_sum > "$OUT/memlog.txt" 2>/dev/null
echo "memlog lines: $(wc -l < "$OUT/memlog.txt")"
rm -rf "$APP"
