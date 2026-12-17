#!/usr/bin/env bash
# compat10: build the slot binary; print the errors (if any) and BUILD_RC.
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-8}
cargo build --release -p jdruby > /tmp/c10_build.txt 2>&1
rc=$?
grep -E "^error" -A14 /tmp/c10_build.txt | head -60
echo "BUILD_RC=$rc"
