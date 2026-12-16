#!/usr/bin/env bash
# rt23 (box, slot): reapply the patches, run the GC unit tests once, build the
# release binary and copy it to ~/jdruby/rt23-bin/<tag>/jdruby.
# usage: bash bench/gc/rt23_build.sh <tag> [tests]
set -uo pipefail
TAG="${1:?tag}"
bash bench/gc/rt23_reapply.sh $(ls bench/gc/rt23_p*.py | sort -V) || exit 1
if [ "${2:-}" = tests ]; then
  timeout 900 cargo test --release -p jdruby-gc 2>&1 | grep -E "^test result|FAILED|panicked|failures:" | head -20
fi
cargo build --release 2>&1 | grep -E "^error|-->" | head -20
mkdir -p ~/jdruby/rt23-bin/$TAG
cp "$CARGO_TARGET_DIR/release/jdruby" ~/jdruby/rt23-bin/$TAG/jdruby && echo "BIN ~/jdruby/rt23-bin/$TAG/jdruby"
