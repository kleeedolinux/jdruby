#!/usr/bin/env bash
# Run unit-test binaries N times each (copies, so the slot can rebuild):
#   bash bench/gc/testloop.sh <runs> <test-binary>...
# Prints one line per binary: passes/runs and the first failure's tail.
set -u
N="$1"; shift
for t in "$@"; do
  ok=0; first=""
  for i in $(seq "$N"); do
    if o=$(timeout 600 "$t" --test-threads 4 2>&1); then
      ok=$((ok + 1))
    elif [ -z "$first" ]; then
      first=$(echo "$o" | grep -E "panicked|FAILED|abort|JDGC" | head -5)
    fi
  done
  echo "$(basename "$t"): $ok/$N ${first:+first failure: $first}"
done
