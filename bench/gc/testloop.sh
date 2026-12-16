#!/usr/bin/env bash
# Run unit-test binaries N times each (copies, so the slot can rebuild):
#   bash bench/gc/testloop.sh <runs> <test-binary>...
# Prints one line per binary: passes/runs and the first failure's tail.
# A run that takes longer than TL seconds (default 180; the gc suite needs
# ~15 s) is killed and counted as a hang, naming the tests still running.
set -u
N="$1"; shift
TL="${TL:-180}"
for t in "$@"; do
  ok=0; hang=0; first=""
  for i in $(seq "$N"); do
    o=$(timeout -s KILL "$TL" "$t" --test-threads 4 2>&1); rc=$?
    if [ $rc -eq 0 ]; then
      ok=$((ok + 1))
    else
      if [ $rc -eq 137 ]; then
        hang=$((hang + 1))
        # tests started but never finished
        stuck=$(echo "$o" | grep -oE "^test [^ ]+ \.\.\. *$" | awk '{print $2}' | tr '\n' ' ')
        msg="HANG after ${TL}s, still running: $stuck $(echo "$o" | grep -E "panicked|FAILED" | head -3)"
      else
        msg=$(echo "$o" | grep -E "panicked|FAILED|abort|JDGC" | head -5)
      fi
      [ -z "$first" ] && first="$msg"
    fi
  done
  echo "$(basename "$t"): $ok/$N hangs=$hang ${first:+first failure: $first}"
done
