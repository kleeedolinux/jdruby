#!/usr/bin/env bash
# compat6: the full gate on a frozen dir $1 (tools/compat6_freeze.sh), as compat5_gate.sh plus
# --timeout 120 for conform and the openssl diffs. JDRUBY_LIB points at the frozen lib.
D=$1
B=$D/jdruby
cd "$D" || exit 1
export JDRUBY_LIB=$D/lib:$HOME/jdruby/stdlib-4.0
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --timeout 120 | grep -a 'TOTAL\|FAIL\|fail' | tr '\n' ' ')"; done
bash tools/stdlib_test.sh $B --quiet --timeout 120 > $D/stdlib.log 2>&1
echo "stdlib: $(grep TOTAL $D/stdlib.log) $(grep -aE '^  (fail|crash|timeout) ' $D/stdlib.log | tr '\n' ' ')"
echo "native: $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
echo "capi: $(bash tests/capi/run.sh $B 2>&1 | tail -1)"
echo "openssl: $(bash tests/openssl/_diff.sh $B 2>&1 | grep -c '^PASS') pass, fails: $(bash tests/openssl/_diff.sh $B 2>&1 | grep '^FAIL' | tr '\n' ' ')"
JD=$B W=$D/rapp PORT=${PORT:-3896} bash tools/gem_rails_app.sh > $D/rails_app.log 2>&1
echo "rails_app: $(grep -a 'fails:' $D/rails_app.log | tail -1)"
echo GATE_DONE
