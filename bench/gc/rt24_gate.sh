#!/usr/bin/env bash
# rt24: GC gate on a frozen binary (run from the slot dir, nohup).
#   bash bench/gc/rt24_gate.sh <outdir> <binary-named-jdruby> [railsnew_runs=20] [VAR=val ...]
# The VAR=val settings (e.g. JDRUBY_GC_CONCURRENT=1) apply to every step.
# Steps: conform tiers 0/1/2 + tiers 1/2 STRESS+VERIFY(+CONC_STRESS), stdlib,
# gem_rails_app, crash campaign app_flow 80x12 + mailer loop, rails-new loop
# with JDRUBY_HASH_CHECK + JDRUBY_GC_CHECK_LARGE. Ports: rt24 block 24000-24999.
set -u
O="${1:?outdir}"; B="${2:?binary}"; N="${3:-20}"; shift 3
for kv in "$@"; do export "$kv"; done
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-120000}"
mkdir -p "$O"
P="$O/progress.log"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$P"; }
echo "env: $*" >> "$P"; md5sum "$B" >> "$P"
step conform
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet 2>&1 | grep -E 'TOTAL|REGRESS' -A3 | head -5)"; done >> "$P" 2>&1
for t in 1 2; do echo "tier $t stress+verify: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_GC_CONC_STRESS=1 JDRUBY_TIER=$t timeout 3600 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 180 2>&1 | grep -E 'TOTAL|REGRESS' -A3 | head -5)"; done >> "$P" 2>&1
step stdlib; timeout 3600 bash tools/stdlib_test.sh "$B" > "$O/stdlib.log" 2>&1; grep TOTAL "$O/stdlib.log" >> "$P"
step rails_app; JD="$B" W="$HOME/jdruby/rt24-railsapp" PORT=$((24100 + RANDOM % 100)) timeout 3600 bash tools/gem_rails_app.sh > "$O/rails_app.log" 2>&1; grep -h "fails:" "$O/rails_app.log" | tail -1 >> "$P"
step app_flow; JD="$B" OUT="$HOME/jdruby/rt24-campaign/app_flow" timeout 7200 bash tools/crash_campaign.sh app_flow 80 12 > "$O/app_flow.log" 2>&1; tail -1 "$O/app_flow.log" >> "$P"
step mailer
APP="$HOME/jdruby/rt24-railsapp/app"
JD="$B" OUT="$HOME/jdruby/rt24-campaign/mailer" timeout 7200 bash tools/crash_campaign.sh "cmd:cd $APP && jdruby bin/rails generate mailer M\$RUN --pretend" 3000 4 > "$O/mailer.log" 2>&1; tail -1 "$O/mailer.log" >> "$P"
step railsnew
for k in 1 2 3 4; do
  JD="$B" bash bench/gc/rt18_fresh.sh "rt24-$k" $(( (N + 3) / 4 )) JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$O/railsnew-$k.log" 2>&1 &
done
wait
grep -h "bad of" "$O"/railsnew-*.log >> "$P"
step done
