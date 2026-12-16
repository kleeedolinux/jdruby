#!/usr/bin/env bash
# rt19: run the jdruby-gc unit tests N times (release); print failures
N="${1:-50}"
cd "$(dirname "$0")/../.." || exit 1
cargo test --release -p jdruby-gc --no-run > /dev/null 2>&1
fail=0
for i in $(seq "$N"); do
  if ! cargo test --release -p jdruby-gc > "/tmp/rt19_u$i.txt" 2>&1; then
    fail=$((fail+1)); grep -E "FAILED|panicked" "/tmp/rt19_u$i.txt" | head -3
  else
    rm -f "/tmp/rt19_u$i.txt"
  fi
done
echo "unit x$N: $fail failed (load $(cut -d' ' -f1-3 /proc/loadavg))"
