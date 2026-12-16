#!/usr/bin/env bash
# obj1: full verification of the binary in ~/jdruby/obj1-out/bin-<slot>/jdruby
# (built by obj1_t0.sh in this slot). Prints one line per step.
cd "$(dirname "$0")/.."
B=~/jdruby/obj1-out/bin-$(basename "$PWD")/jdruby
echo "stress t1: $(JDRUBY_GC_STRESS=1 JDRUBY_TIER=1 timeout 3000 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | tail -1)"
echo "stdlib: $(timeout 2400 bash tools/stdlib_test.sh $B 2>&1 | tail -1)"
echo "stdlib stress: $(JDRUBY_GC_STRESS=1 timeout 3600 bash tools/stdlib_test.sh $B 2>&1 | tail -1)"
echo "capi: $(timeout 1800 bash tests/capi/run.sh $B 2>&1 | tail -2 | tr '\n' ' ')"
echo "capi stress: $(JDRUBY_GC_STRESS=1 timeout 2400 bash tests/capi/run.sh $B 2>&1 | tail -2 | tr '\n' ' ')"
echo "cli: $(cargo test --release -p jdruby --test cli 2>&1 | grep -E '^test result|FAILED' | tr '\n' ' ')"
for i in 1 2 3; do
  echo "rails $i: $(JD=$B W=$HOME/jdruby/obj1-rails-$(basename "$PWD") PORT=$((3590 + ${#PWD} % 7)) timeout 2400 bash tools/gem_rails_app.sh 2>&1 | grep -E 'fails|FAIL|measure|SIGSEGV' | tr '\n' ' ')"
done
