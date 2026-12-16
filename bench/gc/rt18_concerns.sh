#!/usr/bin/env bash
# rt18: loop std14's concerns_test SIGSEGV repro with private logs.
#   bash bench/gc/rt18_concerns.sh <tag> <n> [ENV=VAL...]
set -u
TAG="$1"; N="$2"; shift 2
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$HOME/jdruby/rt18-loop/$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
bad=0
for i in $(seq "$N"); do
  env JDRUBY_SEGV_BT=1 "$@" JD="$JD" bash "$ROOT/tests/gems/rails_suite/run1.sh" actionpack test/dispatch/routing/concerns_test.rb 180 > "$OUT/run$i.log" 2>&1
  r=$(tail -1 "$OUT/run$i.log")
  if [ "$r" != "rc=0" ]; then bad=$((bad+1)); echo "run $i $r"; else rm -f "$OUT/run$i.log"; fi
done
echo "$TAG: $bad bad of $N (load $(cut -d' ' -f1-3 /proc/loadavg))"
