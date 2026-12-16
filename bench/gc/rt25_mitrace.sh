#!/usr/bin/env bash
# rt25: Rails run with the sampled mimalloc tracer; live set at the peak
# snapshot. Not a timing run (uprobes slow everything down).
#   bash bench/gc/rt25_mitrace.sh <bindir-with-jdruby> [snap=peak]
BD="${1:?bindir}"; AT="${2:-peak}"
D="$(cd "$(dirname "$0")" && pwd)"
B="$(readlink -f "$BD/jdruby")"
OUT="$HOME/rt25w/out/mi"; APP="$HOME/rt25w/app-mi"
rm -rf "$OUT" "$APP"; mkdir -p "$OUT"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
sed "s#BINPATH#$B#g" "$D/rt25_mi.bt" > "$OUT/mi.bt"
sudo BPFTRACE_STRLEN=200 BPFTRACE_PERF_RB_PAGES=4096 timeout 900 bpftrace "$OUT/mi.bt" > "$OUT/events.txt" 2> "$OUT/bpf.err" &
BP=$!
sleep 8
export JDRUBY_LIB="$D/../../lib:$HOME/jdruby/stdlib-4.0"
( IMPL=jd W="$APP" JD="$B" PORT=$((25000 + RANDOM % 1000)) JDRUBY_GC_MEMSNAP="$OUT/memsnap.req" OUT="$OUT" IDLE=5 \
  timeout 800 bash "$D/rt25_run.sh" 20 20 > "$OUT/run.txt" 2>&1 ) &
RP=$!
for i in $(seq 1 1600); do grep -q "^$AT " "$OUT/snaps.txt" 2>/dev/null && break; kill -0 $RP 2>/dev/null || break; sleep 0.5; done
sudo pkill -INT -f "bpftrace $OUT/mi.bt"; wait $BP
wait $RP
cat "$OUT/run.txt" | head -8; tail -3 "$OUT/bpf.err"
ls -la "$OUT/events.txt"
python3 "$D/rt25_mi.py" "$OUT/events.txt" 4
rm -rf "$APP"
