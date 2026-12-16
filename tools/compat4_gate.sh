#!/usr/bin/env bash
# compat4: the full gate on a frozen dir $1 (jdruby + lib + tools + tests, made by
# tools/compat4_freeze_run.sh); runs inside the frozen dir so slot re-uploads cannot disturb it.
D=$1
B=$D/jdruby
cd "$D" || exit 1
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"; done
bash tools/stdlib_test.sh $B --quiet > $D/stdlib.log 2>&1
echo "stdlib: $(grep TOTAL $D/stdlib.log) $(grep -aE '^  (fail|crash|timeout) ' $D/stdlib.log | tr '\n' ' ')"
echo "native: $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
echo "capi: $(bash tests/capi/run.sh $B 2>&1 | tail -1)"
JD=$B W=$D/rapp PORT=3893 bash tools/gem_rails_app.sh > $D/rails_app.log 2>&1
echo "rails_app: $(grep -a 'fails:' $D/rails_app.log | tail -1)"
echo GATE_DONE
