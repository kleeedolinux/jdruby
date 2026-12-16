#!/usr/bin/env bash
# gcx: one Rails server run (warm + measured window) through the quiet lane
# with GC/memory stats. Own dirs (~/gcxw), ports 26000-26999.
#   bash bench/gc/gcx_server.sh <tag> jd <bindir-with-jdruby> [VAR=val ...]
#   bash bench/gc/gcx_server.sh <tag> cruby|yjit [VAR=val ...]
# env: SECS (20) WARM (20) GCX_NOQ=1 (no lane: correctness runs only)
#      GCX_PERF=1 (perf record of the measured window -> $OUT/perf.data)
TAG="${1:?tag}"; IMPL="${2:?jd|cruby|yjit}"; shift 2
BD=""; if [ "$IMPL" = jd ]; then BD="${1:?bindir}"; shift; fi
D="$(cd "$(dirname "$0")" && pwd)"
SRC=cruby; [ "$IMPL" = jd ] && SRC=jd
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/gcxw/app-$TAG"; OUT="$HOME/gcxw/out/$TAG"
rm -rf "$APP" "$OUT"; mkdir -p "$OUT"; cp -r "$HOME/perf1/apps/$SRC" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
export JDRUBY_LIB="$D/../../lib:$HOME/jdruby/stdlib-4.0"
[ -n "${GCX_LIB:-}" ] && export JDRUBY_LIB="$GCX_LIB:$HOME/jdruby/stdlib-4.0"
Q="bash $D/../../tools/quiet.sh"; [ -n "${GCX_NOQ:-}" ] && Q=""
Y=""; [ "$IMPL" = yjit ] && Y="YJIT=1"
PF=""; [ -n "${GCX_PERF:-}" ] && { sudo sysctl -q kernel.perf_event_paranoid=-1; PF="PERF=$OUT/perf.data"; }
echo "load: $(cut -d' ' -f1-3 /proc/loadavg)"
$Q env "$@" $Y $PF ${GCX_PERF:+PERF_OPTS="-F 1999 ${GCX_PERF_G:+--call-graph fp}"} W="$APP" JD="$BD/jdruby" PORT=$((26000 + RANDOM % 1000)) \
  JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 OUT="$OUT" timeout 600 bash "$H" "$SRC" server "${SECS:-20}" "${WARM:-20}" 2>&1 | grep -E "^result|gcstat|count_objects|note:"
echo "rc=${PIPESTATUS[0]}"
L="$OUT/server.log"
grep -hE "JDGC phases|JDGC wall|JDGC pauses|JDGC old|JDGC concurrent|JDGC census|JDGC stacks|JDGC evac|JDGC gcx|^JDMEM|JDGC: |JDGC verify|JDGC check|panicked|SEGV|Segmentation" "$L" | cut -c1-700
grep -h "JDGC memlog" "$L" | grep -v memlog_sum > "$OUT/memlog.txt" 2>/dev/null
grep -h "JDGC PAUSE_LIMIT\|JDGC trace" "$L" > "$OUT/pauselog.txt" 2>/dev/null
echo "memlog lines: $(wc -l < "$OUT/memlog.txt") pauselog lines: $(wc -l < "$OUT/pauselog.txt")"
rm -rf "$APP"
