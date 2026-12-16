#!/usr/bin/env bash
# Intermittent SIGSEGV (2 of 15 runs) in actionpack test/dispatch/routing/concerns_test.rb.
#   JD=<jdruby> bash tests/gems/repro/std14_concerns_segv.sh [runs] [extra env assignments...]
# Prints the rc histogram; keeps the logs of crashing runs in /tmp/std14_segv_<i>.log.
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
N="${1:-15}"; shift
for i in $(seq 1 "$N"); do
  env "$@" JD="$JD" bash "$ROOT/tests/gems/rails_suite/run1.sh" actionpack test/dispatch/routing/concerns_test.rb 120 > /tmp/std14_segv_$i.log 2>&1
  r=$(tail -1 /tmp/std14_segv_$i.log); echo "$r"
  [ "$r" = "rc=0" ] && rm -f /tmp/std14_segv_$i.log
done | sort | uniq -c
