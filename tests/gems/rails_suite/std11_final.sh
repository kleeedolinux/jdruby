#!/usr/bin/env bash
# std11 final check list on one binary (box). bash tests/gems/rails_suite/std11_final.sh <binary>
B="${1:?binary}"; R="$(cd "$(dirname "$0")/../../.." && pwd)"; cd "$R" || exit 2
for t in 0 1 2; do echo "conform tier $t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json 2>&1 | tail -1)"; done
echo "stdlib: $(bash tools/stdlib_test.sh "$B" 2>&1 | tail -1)"
echo "stdlib stress: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 bash tools/stdlib_test.sh "$B" 2>&1 | tail -1)"
echo "openssl: $(bash tests/openssl/_diff.sh "$B" 2>&1 | grep -E '^(PASS|FAIL)' | tr '\n' ' ')"
echo "openssl stress: $(JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 bash tests/openssl/_diff.sh "$B" 2>&1 | grep -cE '^PASS') PASS, $(JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 bash tests/openssl/_diff.sh "$B" 2>&1 | grep -E '^FAIL' | tr '\n' ' ')"
bash tests/openssl/_cross.sh "$B" > /tmp/std11_cross.log 2>&1; echo "cross rc=$?"
(cd "$R" && echo "capi: $(bash tests/capi/run.sh "$B" 2>&1 | tail -1)")
(cd "$R" && echo "$(bash tests/capi/ext_run.sh "$B" 2>&1 | tail -1)")
(cd "$R" && echo "$(bash tests/native/run.sh "$B" 2>&1 | tail -1)")
for s in rails rails_ar; do
  SMOKE="$R/tests/gems/$s.rb" NOINSTALL=1 JD="$B" bash tools/gemtest.sh rails > /dev/null 2>&1
  L="$HOME/jdruby/gems-test/logs/rails.jd.smoke.log"
  echo "smoke $s: ok=$(grep -c '^ok' "$L") $(grep -E 'fails:' "$L" | tail -1)"
done
echo "ffi_pinned: $(bash tests/gems/ffi_pinned.sh 2>&1 | tail -1)"
for k in minimal full; do
  rm -rf /tmp/std11rn-$k
  o=$(W=/tmp/std11rn-$k JD="$B" PORT=$((3620 + ${#k})) bash tools/gem_rails_new.sh $k 2>&1)
  echo "rails new $k: $(echo "$o" | grep -cE '^ok') ok; $(echo "$o" | grep -E '^FAIL' | tr '\n' ' ')"
done
echo "cargo test jdruby-core: $(cargo test --release -p jdruby-core 2>&1 | grep -E '^test result' | tr '\n' ' ')"
