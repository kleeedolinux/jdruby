#!/usr/bin/env bash
# gcx5 (from gcx3_gate.sh; campaign at concurrency 4, mode soak adds a 10-minute Rails soak under VERIFY): gate of a frozen binary dir (binary named jdruby), detached-safe.
#   setsid -f nohup bash bench/gc/gcx5_gate.sh <bindir> <outdir> <mode> [VAR=val ...]
# mode: quick (conform + stdlib), full (+ rails app x3, app_flow 80),
#       long (+ mailer 3000, rails-new x100 with HASH_CHECK + CHECK_LARGE).
# Run it from a FROZEN copy of the tree (tools, tests, lib, bench, shim):
# re-uploading the slot removes files under a running suite. VAR=val are
# exported for every step. Steps append to <outdir>/progress.log; "GATE DONE".
BD="${1:?bindir}"; OUT="${2:?outdir}"; MODE="${3:-full}"; shift 3 2>/dev/null
for kv in "$@"; do export "$kv"; done
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$ROOT" || exit 1
B="$BD/jdruby"; mkdir -p "$OUT"; P="$OUT/progress.log"; : > "$P"
TAG="$(basename "$OUT")"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" RT_LIB="$ROOT/lib"
say() { echo "$(date +%H:%M:%S) $* (load $(cut -d' ' -f1 /proc/loadavg))" >> "$P"; }
say "env: $* md5 $(md5sum "$B" | cut -c1-8)"
for t in 0 1 2; do
  say "conform plain t$t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 180 2>&1 | grep TOTAL)"
done
for t in 0 1 2; do
  say "conform stress+verify t$t: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 240 2>&1 | grep TOTAL)"
done
say "stdlib: $(bash tools/stdlib_test.sh "$B" 2>&1 | grep TOTAL | tr '\n' ' ')"
if [ "$MODE" != quick ]; then
  for i in 1 2 3; do say "gem_rails_app $i: $(JD="$B" W="$OUT/railsapp" bash tools/gem_rails_app.sh 2>&1 | grep -E 'fails:' | tail -1)"; done
  say "app_flow: $(JD="$B" OUT="$OUT/app_flow" bash tools/crash_campaign.sh app_flow 80 4 2>&1 | tail -1)"
fi
if [ "$MODE" = long ]; then
  APP="$OUT/railsapp/app"
  say "mailer: $(JD="$B" OUT="$OUT/mailer" timeout 7200 bash tools/crash_campaign.sh "cmd:cd $APP && jdruby bin/rails generate mailer M\$RUN --pretend" 3000 4 2>&1 | tail -1)"
  for k in 1 2 3 4; do
    JD="$B" bash bench/gc/rt18_fresh.sh "$TAG-$k" 25 JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$OUT/railsnew-$k.log" 2>&1 &
  done
  wait
  say "rails-new: $(grep -h 'bad of' "$OUT"/railsnew-*.log | tr '\n' ' ')"
fi
if [ "$MODE" = long ] || [ "$MODE" = soak ]; then
  say "soak 600s verify every 20: $(bash bench/gc/rt24_soak.sh "gcx5soak-$TAG-$$" "$BD" 600 20 2>&1 | grep -E '^result|^rc=|bad lines' | tr '\n' ' ' | cut -c1-400)"
fi
say "GATE DONE"
