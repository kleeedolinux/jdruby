#!/usr/bin/env bash
# rt22: final checks on one slot (run from the slot dir under nohup):
#   bash bench/gc/rt22_final.sh <outdir> [railsnew_runs=20]
# rt22_gate.sh (build + gate), crash campaign app_flow x40 + conform_stress x4,
# gc unit tests x50, then a conform rerun of tiers 2 / tier-1 stress (timeouts
# under box load show up as TIMEOUT, not FAIL).
set -u
O="${1:?outdir}"; N="${2:-20}"
[ -f ~/.cargo/env ] && . ~/.cargo/env
bash bench/gc/rt22_gate.sh "$O" "$N" 4
B="$O/bin/jdruby"
[ -x "$B" ] || exit 1
JD="$B" OUT="$O/camp-app" bash tools/crash_campaign.sh app_flow 40 4 > "$O/camp-app.log" 2>&1
JD="$B" OUT="$O/camp-cs" bash tools/crash_campaign.sh conform_stress 4 2 > "$O/camp-cs.log" 2>&1
ok=0; bad=0
for i in $(seq 1 50); do
  if cargo test --release -p jdruby-gc > "$O/unit-last.log" 2>&1 && grep -q "test result: ok" "$O/unit-last.log"; then ok=$((ok+1)); else bad=$((bad+1)); cp "$O/unit-last.log" "$O/unit-fail-$i.log"; fi
done
echo "unit x50: ok=$ok bad=$bad" > "$O/unit50.log"
echo "rerun tier 2: $(JDRUBY_TIER=2 timeout 1800 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)" > "$O/conform-rerun.log"
echo "rerun tier 1 stress+verify: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=1 timeout 3600 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep -E "TOTAL|FAIL|TIMEOUT" | head -8)" >> "$O/conform-rerun.log"
echo "$(date +%T) final done" >> "$O/progress.log"
