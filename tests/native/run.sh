#!/usr/bin/env bash
# Runs tests/native/*.rb with jdruby and compares to *.expected
# (07_fiddle.rb is compared against the reference CRuby running the same script).
#   tests/native/run.sh [jdruby] [ref-ruby]      set STRESS=1 to also run under JDRUBY_GC_STRESS=1
J=${1:-$HOME/jdruby/target-nat/release/jdruby}
REF=${2:-$HOME/jdruby/ref/bin/ruby}
cd "$(dirname "$0")"
pass=0; fail=0
for f in [0-9]*.rb; do
  envs=$(sed -n '1s/^# env: //p' "$f")
  exp="${f%.rb}.expected"
  if [ "$f" = 07_fiddle.rb ]; then "$REF" "$f" > /tmp/native_exp.txt 2>&1; exp=/tmp/native_exp.txt; fi
  for mode in normal ${STRESS:+stress}; do
    extra=""; [ $mode = stress ] && extra="JDRUBY_GC_STRESS=1"
    out=$(env $envs $extra "$J" "$f" 2>/dev/null)
    if [ -f "$exp" ] && [ "$out" = "$(cat "$exp")" ]; then pass=$((pass+1)); echo "PASS $f ($mode)"
    else fail=$((fail+1)); echo "FAIL $f ($mode)"; diff <(echo "$out") "$exp" | head -10; fi
  done
done
echo "native: $pass passed, $fail failed"
