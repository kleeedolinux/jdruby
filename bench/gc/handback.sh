#!/usr/bin/env bash
# Every hand-back check of a GC/runtime round, one log line per check (run on
# the box from a snapshot of the repo root, under nohup):
#   bash bench/gc/handback.sh <jdruby-binary> [rails-new-runs]
set -u
J="${1:?usage: handback.sh <binary> [rails-new-runs]}"
RN="${2:-20}"
for t in 0 1 2; do
  echo "== conform tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl "$J" --baseline tests/baseline.json 2>&1 | grep TOTAL)"
done
for t in 0 1 2; do
  echo "== conform stress+verify+check tier $t: $(JDRUBY_TIER=$t JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_GC_CHECK=1 python3 tools/conform.py --impl "$J" --baseline tests/baseline.json --timeout 180 2>&1 | grep -E "TOTAL|timeout|REGRESS" | tr '\n' ' ')"
done
echo "== stdlib: $(bash tools/stdlib_test.sh "$J" 2>&1 | tail -1)"
echo "== stdlib stress+check: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 bash tools/stdlib_test.sh "$J" 2>&1 | tail -1)"
echo "== capi: $(bash tests/capi/run.sh "$J" 2>&1 | tail -1)"
echo "== ext: $(bash tests/capi/ext_run.sh "$J" 2>&1 | tail -1)"
echo "== native: $(bash tests/native/run.sh "$J" 2>&1 | tail -1)"
echo "== native stress: $(STRESS=1 bash tests/native/run.sh "$J" 2>&1 | tail -1)"
JD="$J" NOINSTALL=1 SMOKE=$PWD/tests/gems/rails.rb bash tools/gemtest.sh rails >/dev/null 2>&1
L=~/jdruby/gems-test/logs/rails.jd.smoke.log
echo "== rails smoke: ok=$(grep -c '^ok ' $L) last=$(tail -1 $L)"
JD="$J" NOINSTALL=1 SMOKE=$PWD/tests/gems/rails_ar.rb bash tools/gemtest.sh rails >/dev/null 2>&1
echo "== rails_ar smoke: ok=$(grep -c '^ok ' $L) last=$(tail -1 $L)"
JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 GEMTEST_TIMEOUT=2400 JD="$J" NOINSTALL=1 SMOKE=$PWD/tests/gems/rails.rb bash tools/gemtest.sh rails >/dev/null 2>&1
echo "== rails smoke stress+check: ok=$(grep -c "^ok " $L) last=$(tail -1 $L)"
bad=0
for i in $(seq "$RN"); do
  o=$(W=$HOME/jdruby/railsnew-rt11 JD="$J" bash tools/gem_rails_new.sh minimal 2>&1)
  if echo "$o" | grep -q '^FAIL'; then bad=$((bad+1)); echo "rails new run $i:"; echo "$o" | grep -A8 '^FAIL' | head -10; fi
done
echo "== rails new minimal: $bad failures in $RN runs"
# pause limit: every CPU-bound pause > 500 us fails (descheduled ones are
# reported, not failed)
pl=$(JDRUBY_GC_PAUSE_LIMIT_US=500 bash bench/gc/pauses.sh "$J" 2>&1)
over=$(echo "$pl" | awk 'NR>1 && $8 ~ /^[0-9]+$/ && $8>0 {print $1"="$8}' | tr '\n' ' ')
desch=$(echo "$pl" | awk 'NR>1 && $9 ~ /^[0-9]+$/ {s+=$9} END {print s+0}')
if [ -n "$over" ]; then echo "== pause limit 500us: FAIL over: $over (descheduled $desch)"; else echo "== pause limit 500us: ok (descheduled $desch)"; fi
