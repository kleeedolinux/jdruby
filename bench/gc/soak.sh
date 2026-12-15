#!/usr/bin/env bash
# GC soak (items: evacuation crash hunt, rooting): run from a snapshot dir.
#   bash bench/gc/soak.sh <binary> <conform-rounds> <spec-loops>
# 1. conform suite x rounds in JDRUBY_TIER=0/1/2 with evacuation forced and
#    STRESS+VERIFY+CHECK; prints pass counts per round.
# 2. ruby/spec core/hash/transform_keys_spec.rb x loops, default env and
#    with STRESS+CHECK; prints non-ok runs (exit code / last line).
set -u
JD="$1"; R="${2:-10}"; L="${3:-200}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
EV="JDRUBY_GC_EVAC_PCT=100 JDRUBY_GC_EVAC_KB=65536 JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_GC_CHECK=1"
for t in 0 1 2; do
  for i in $(seq "$R"); do
    o=$(env $EV JDRUBY_TIER=$t python3 "$ROOT/tools/conform.py" --impl "$JD" --baseline "$ROOT/tests/baseline.json" --jobs 8 --timeout 120 2>&1 | tail -3 | tr '\n' ' ')
    echo "conform evac tier=$t round=$i: $o"
  done
done
SPEC=~/jdruby/ext/spec; MS=~/jdruby/ext/mspec/bin/mspec-run
for mode in default stress; do
  bad=0
  for i in $(seq "$L"); do
    if [ $mode = stress ]; then e="JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1"; else e="JDRUBY_X=1"; fi
    o=$(cd "$SPEC" && env $e timeout 300 "$JD" "$MS" core/hash/transform_keys_spec.rb 2>&1); rc=$?
    if [ $rc -ne 0 ] || ! echo "$o" | grep -q " 0 failures, 0 errors"; then
      bad=$((bad + 1)); echo "transform_keys $mode run $i rc=$rc: $(echo "$o" | tail -2 | tr '\n' ' ')"
    fi
  done
  echo "transform_keys $mode: $bad bad of $L"
done
echo SOAK DONE
