#!/bin/bash
# cpx7: user instructions per operation = (I(2N) - I(N)) / N, per switch set to 0.
#   bash bench/cpx7_ops.sh <jdruby binary> [N]   (run through tools/quiet.sh)
B=${1:?bin}; N=${2:-2000000}; D="$(cd "$(dirname "$0")" && pwd)"
ins() { # env... -- op n
  local e=(); while [ "$1" != -- ]; do e+=("$1"); shift; done; shift
  env "${e[@]}" perf stat -x, -e instructions:u -o /tmp/cpx7_ps.csv "$B" "$D/cpx7_ops.rb" "$1" "$2" >/dev/null 2>&1
  awk -F, '$3 == "instructions:u" {print $1}' /tmp/cpx7_ps.csv
}
for cfg in base JDRUBY_DUP_FAST=0 JDRUBY_DUP_SKIP_ICOPY=0 JDRUBY_INTERP_DIRECT=0 JDRUBY_INTERP_SYM=0 JDRUBY_RE_FAST=0 JDRUBY_RE_TEST_NOREGION=0; do
  ev=JDRUBY_TIER=2; [ "$cfg" = base ] || ev="$ev $cfg"
  line="$cfg:"
  for op in dup sdup interp match sub; do
    a=$(ins $ev -- $op $N); b=$(ins $ev -- $op $((2 * N)))
    line="$line $op=$(( (b - a) / N ))"
  done
  echo "$line"
done
