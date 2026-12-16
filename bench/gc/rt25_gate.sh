#!/usr/bin/env bash
# rt25: gate for non-GC memory changes on a frozen binary (run from the slot
# dir with nohup). Steps: conform tiers 0/1/2 (+ tier 1/2 STRESS+VERIFY),
# stdlib, gem_rails_app, crash campaign app_flow 80x12. Ports 25000-25999.
#   bash bench/gc/rt25_gate.sh <outdir> <binary-named-jdruby> [VAR=val ...]
set -u
O="${1:?outdir}"; B="${2:?binary}"; shift 2
for kv in "$@"; do export "$kv"; done
mkdir -p "$O"
P="$O/progress.log"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$P"; }
echo "env: $*" >> "$P"; md5sum "$B" >> "$P"
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
step conform
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 120 2>&1 | grep -E 'TOTAL|REGRESS' -A3 | head -5)"; done >> "$P" 2>&1
for t in 1 2; do echo "tier $t stress+verify: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t timeout 3600 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 180 2>&1 | grep -E 'TOTAL|REGRESS' -A3 | head -5)"; done >> "$P" 2>&1
step stdlib; timeout 3600 bash tools/stdlib_test.sh "$B" > "$O/stdlib.log" 2>&1; grep TOTAL "$O/stdlib.log" >> "$P"
step rails_app; JD="$B" W="$HOME/rt25sb/railsapp" PORT=$((25100 + RANDOM % 100)) timeout 3600 bash tools/gem_rails_app.sh > "$O/rails_app.log" 2>&1; grep -h "fails:" "$O/rails_app.log" | tail -1 >> "$P"
step app_flow; JD="$B" OUT="$HOME/rt25sb/campaign/app_flow" timeout 7200 bash tools/crash_campaign.sh app_flow 80 12 > "$O/app_flow.log" 2>&1; tail -1 "$O/app_flow.log" >> "$P"
step done
