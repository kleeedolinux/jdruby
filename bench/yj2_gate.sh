#!/bin/bash
# yj2: gate on the slot build
cd ~/jdruby/yj2 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
for t in 0 1 2; do echo -n "tier $t: "; JDRUBY_TIER=$t timeout 1800 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL; done
echo -n "tier1 stress: "; JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 timeout 3000 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
echo -n "ic off tier1: "; JDRUBY_CONST_IC=0 JDRUBY_TIER=1 timeout 1800 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
timeout 3000 bash tools/stdlib_test.sh $B 2>&1 | tail -2
timeout 3000 cargo test --release -p jdruby --test cli 2>&1 | grep -E "test result|FAILED|failed" | head
mkdir -p ~/yj2/bin; cp $B ~/yj2/bin/jdruby
JD=~/yj2/bin/jdruby W=~/yj2/gate PORT=3891 timeout 3000 bash tools/gem_rails_app.sh 2>&1 | grep -E "fails:"
rm -rf ~/yj2/gate
