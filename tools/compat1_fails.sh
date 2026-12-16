#!/usr/bin/env bash
# compat1: print the failing example names + first message line of the given spec files
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/ext/spec || exit 1
for f in "$@"; do
  echo "=== $f"
  timeout 60 "$B" -O0 ../mspec/bin/mspec-run "$f" 2>&1 | grep -a -A2 -E "FAILED$|ERROR$" | grep -av "^--" | grep -av "^/home" | cut -c1-200 | head -${N:-12}
done
