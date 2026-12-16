#!/usr/bin/env bash
# compat5: the full gate on a frozen dir $1 (tools/compat5_freeze.sh). Unlike compat4_gate.sh
# it exports JDRUBY_LIB=$D/lib first: a binary finds lib/ through CARGO_MANIFEST_DIR, i.e. the
# LIVE slot tree, so a frozen run otherwise mixed frozen tests with whatever lib/ the slot had
# after later uploads (compat4's 5 tests/lang/19_annotations fails on its frozen copies).
D=$1
B=$D/jdruby
cd "$D" || exit 1
export JDRUBY_LIB=$D/lib:$HOME/jdruby/stdlib-4.0
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep -a 'TOTAL\|FAIL\|fail' | tr '\n' ' ')"; done
bash tools/stdlib_test.sh $B --quiet > $D/stdlib.log 2>&1
echo "stdlib: $(grep TOTAL $D/stdlib.log) $(grep -aE '^  (fail|crash|timeout) ' $D/stdlib.log | tr '\n' ' ')"
echo "native: $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
echo "capi: $(bash tests/capi/run.sh $B 2>&1 | tail -1)"
JD=$B W=$D/rapp PORT=3895 bash tools/gem_rails_app.sh > $D/rails_app.log 2>&1
echo "rails_app: $(grep -a 'fails:' $D/rails_app.log | tail -1)"
echo GATE_DONE
