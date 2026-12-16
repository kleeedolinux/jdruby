#!/usr/bin/env bash
# yj5 landing gate. M = extra env for every run (e.g. "JDRUBY_STACK_PROC=1 JDRUBY_STACK_PROC_CHECK=1").
#   M="..." bash bench/yj5_gate.sh [conform|stress|stdlib|cli|rails|crash|all]
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/yj5 || exit 1
W=${W:-all}
M=${M:-}
[ -n "$M" ] && export $M
if [ "$W" = all ] || [ "$W" = conform ]; then
  for t in 0 1 2; do echo "conform t$t [$M] $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | grep -E 'TOTAL|REGRESS|FAIL' | head -4 | tr '\n' ' ')"; done
fi
if [ "$W" = all ] || [ "$W" = stress ]; then
  for t in 1 2; do echo "stress t$t [$M] $(JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | grep -E 'TOTAL|REGRESS|FAIL' | head -4 | tr '\n' ' ')"; done
fi
if [ "$W" = all ] || [ "$W" = stdlib ]; then
  echo "stdlib [$M] $(timeout 3000 bash tools/stdlib_test.sh $B 2>&1 | tail -2 | tr '\n' ' ')"
fi
if [ "$W" = all ] || [ "$W" = cli ]; then
  echo "cli [$M] $(timeout 3000 cargo test --release -p jdruby --test cli 2>&1 | grep -E '^test result|FAILED|panicked' | head -5 | tr '\n' ' ')"
fi
if [ "$W" = all ] || [ "$W" = rails ]; then
  echo "gem_rails_app [$M] $(W=$HOME/yj5w/railsapp JD=$B PORT=$((7100 + RANDOM % 500)) timeout 3000 bash tools/gem_rails_app.sh 2>&1 | grep -a 'fails\|FAIL' | tail -3 | tr '\n' ' ')"
fi
if [ "$W" = all ] || [ "$W" = crash ]; then
  mkdir -p ~/yj5w/frz && cp $B ~/yj5w/frz/jdruby && rm -rf ~/yj5w/frz/lib && cp -r lib ~/yj5w/frz/lib
  echo "crash app_flow [$M] $(JD=$HOME/yj5w/frz/jdruby timeout 5000 bash tools/crash_campaign.sh app_flow ${CRASH_N:-12} 6 $M 2>&1 | grep -a 'bad of' | tail -1)"
fi
