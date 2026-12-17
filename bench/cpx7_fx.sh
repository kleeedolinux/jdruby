#!/bin/bash
# cpx7: fixed Rails load per switch, 3 interleaved rounds; run from the frozen copy.
#   bash bench/cpx7_fx.sh <jdruby binary> <out file>
B=${1:?bin}; O=${2:?out}; D="$(cd "$(dirname "$0")/.." && pwd)"; cd "$D" || exit 1
: > "$O"
for r in 1 2 3; do
  for cfg in base JDRUBY_DUP_FAST=0 JDRUBY_DUP_SKIP_ICOPY=0 JDRUBY_INTERP_DIRECT=0 JDRUBY_INTERP_SYM=0 JDRUBY_RE_FAST=0 JDRUBY_RE_TEST_NOREGION=0; do
    ev=; [ "$cfg" = base ] || ev="$cfg"
    echo "r$r $cfg $(bash tools/quiet.sh bash bench/cpx5_fixed.sh cpx7_$r jd "$B" $ev 2>&1 | grep -E '^fx|FAIL|did not' | tail -1)" >> "$O"
  done
done
echo done >> "$O"
