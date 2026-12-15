#!/usr/bin/env bash
# GC correctness net (run on the box from the repo root):
#   bash bench/gc/net.sh <jdruby-binary> [loops]
# 1. tests/lang conformance, normal and under JDRUBY_GC_STRESS=1 +
#    JDRUBY_GC_VERIFY=1 (every marking re-verified; a missed barrier aborts)
# 2. tests/stdlib under stress+verify (compared with the reference)
# 3. tests/capi under stress
# 4. jdruby-gc unit tests looped in debug and release
set -u
J="${1:?usage: net.sh <binary> [loops]}"
LOOPS="${2:-100}"
REF=~/jdruby/ref/bin/ruby
echo "== conform normal"
python3 tools/conform.py --impl "$J" --baseline tests/baseline.json 2>&1 | tail -3
echo "== conform stress+verify"
JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 python3 tools/conform.py --impl "$J" --baseline tests/baseline.json --timeout 120 2>&1 | tail -3
echo "== stdlib stress+verify"
fail=0
for f in tests/stdlib/*.rb; do
  [ "$(basename "$f")" = socket.rb ] && continue   # hangs without stress too (resolver)
  exp=$(cd tests/stdlib && timeout 60 "$REF" "$(basename "$f")" 2>&1)
  got=$(cd tests/stdlib && JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 timeout 300 "$J" "$(basename "$f")" 2>&1)
  if [ "$exp" != "$got" ]; then echo "DIFF $f"; fail=$((fail+1)); fi
done
echo "stdlib diffs: $fail"
echo "== capi stress"
JDRUBY_GC_STRESS=1 bash tests/capi/run.sh "$J" 2>&1 | tail -3
echo "== gc unit tests x$LOOPS (debug, release)"
for mode in "" "--release"; do
  bad=0
  for i in $(seq "$LOOPS"); do
    cargo test $mode -q -j4 -p jdruby-gc >/tmp/rt5-gct.log 2>&1 || { bad=$((bad+1)); tail -5 /tmp/rt5-gct.log; }
  done
  echo "gc tests ${mode:-debug}: $bad failures in $LOOPS runs"
done
