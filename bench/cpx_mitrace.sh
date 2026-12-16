#!/usr/bin/env bash
# cpx (copy of gc/rt25_mitrace.sh with own dirs ~/cpxw/mi): Rails run with the sampled mimalloc tracer; live set at the peak
# snapshot. Not a timing run (uprobes slow everything down).
#   bash bench/gc/rt25_mitrace.sh <bindir-with-jdruby> [snap=peak]
BD="${1:?bindir}"; AT="${2:-peak}"
D="$(cd "$(dirname "$0")/gc" && pwd)"
B="$(readlink -f "$BD/jdruby")"
OUT="$HOME/cpxw/mi/out/mi"; APP="$HOME/cpxw/mi/app-mi"
rm -rf "$OUT" "$APP"; mkdir -p "$OUT"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
sed "s#BINPATH#$B#g" "$D/rt25_mi.bt" > "$OUT/mi.bt"
sudo BPFTRACE_MAP_KEYS_MAX=4000000 BPFTRACE_MAX_MAP_KEYS=4000000 timeout 2400 bpftrace "$OUT/mi.bt" > "$OUT/events.txt" 2> "$OUT/bpf.err" &
BP=$!
sleep 8
export JDRUBY_LIB="$D/../../lib:$HOME/jdruby/stdlib-4.0"
( IMPL=jd W="$APP" JD="$B" PORT=$((25000 + RANDOM % 1000)) JDRUBY_GC_MEMSNAP="$OUT/memsnap.req" OUT="$OUT" IDLE=5 \
  timeout 1400 bash "$D/rt25_run.sh" "${SECS:-20}" "${WARM:-20}" > "$OUT/run.txt" 2>&1 ) &
RP=$!
for i in $(seq 1 4000); do grep -q "^$AT " "$OUT/snaps.txt" 2>/dev/null && break; kill -0 $RP 2>/dev/null || break; sleep 0.5; done
sudo pkill -INT -f "bpftrace $OUT/mi.bt"; wait $BP
wait $RP
cat "$OUT/run.txt" | head -8; tail -3 "$OUT/bpf.err"
ls -la "$OUT/events.txt"
python3 "$D/rt25_mi.py" "$OUT/events.txt" 4; python3 "$D/rt25_mi.py" "$OUT/events.txt" 1 | head -25
rm -rf "$APP"
