#!/usr/bin/env bash
# cg11: the hand-back check list in one go. Usage: checks.sh <binary> <logdir>
# (run from the repo root; each section's tail goes to <logdir>/summary.txt)
B=${1:?binary}; L=${2:?logdir}
mkdir -p "$L"
S="$L/summary.txt"
: > "$S"
sec() { echo "== $1" >> "$S"; }
sec matrix; bash crates/jdruby/bench/matrix.sh "$B" > "$L/matrix.log" 2>&1; cat "$L/matrix.log" >> "$S"
sec stress; JDRUBY_GC_STRESS=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet > "$L/stress.log" 2>&1; tail -3 "$L/stress.log" >> "$S"
sec verify; JDRUBY_GC_VERIFY=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet > "$L/verify.log" 2>&1; tail -3 "$L/verify.log" >> "$S"
sec stdlib; bash tools/stdlib_test.sh "$B" > "$L/stdlib.log" 2>&1; tail -3 "$L/stdlib.log" >> "$S"
sec capi; bash tests/capi/run.sh "$B" > "$L/capi.log" 2>&1; tail -3 "$L/capi.log" >> "$S"
sec ext; bash tests/capi/ext_run.sh "$B" > "$L/ext.log" 2>&1; tail -3 "$L/ext.log" >> "$S"
sec native; bash tests/native/run.sh "$B" > "$L/native.log" 2>&1; tail -3 "$L/native.log" >> "$S"
sec rails; JD="$B" NOINSTALL=1 SMOKE=$PWD/tests/gems/rails.rb bash tools/gemtest.sh rails > "$L/rails.log" 2>&1
grep -c "^ok" ~/jdruby/gems-test/logs/rails.jd.smoke.log >> "$S"; grep "fails:" ~/jdruby/gems-test/logs/rails.jd.smoke.log >> "$S"
echo DONE >> "$S"
