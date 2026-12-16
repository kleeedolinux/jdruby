#!/usr/bin/env bash
# compat2: the full gate on a frozen binary dir $1 (contains jdruby); run from the slot on the box.
D=$1
B=$D/jdruby
cd ~/jdruby/compat2 || exit 1
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"; done
echo "stdlib: $(bash tools/stdlib_test.sh $B --quiet 2>&1 | grep TOTAL)"
echo "native: $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
JD=$B W=$D/rapp PORT=3791 bash tools/gem_rails_app.sh > $D/rails_app.log 2>&1
echo "rails_app: $(grep -a 'fails:' $D/rails_app.log | tail -1)"
echo GATE_DONE
