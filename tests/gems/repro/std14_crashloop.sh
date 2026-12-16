#!/usr/bin/env bash
# run one Rails test file N times with binary JD, print rc histogram
#   JD=... bash std14_crashloop.sh <component> <file> <n>
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
C="$1"; F="$2"; N="${3:-10}"
for i in $(seq 1 "$N"); do
  JD="$JD" bash "$ROOT/tests/gems/rails_suite/run1.sh" "$C" "$F" 120 > /tmp/std14_cl_$i.log 2>&1
  tail -1 /tmp/std14_cl_$i.log
done | sort | uniq -c
