#!/usr/bin/env bash
# gcx (box, slot dir): build the release binary of the slot's sources and
# copy it to ~/gcxw/bin/<tag>/jdruby. Optional GC unit tests first.
#   bash bench/gc/gcx_build.sh <tag> [tests[=N]]
# Log: ~/gcxw/build-<tag>.log; last line "BIN <path> <md5>" or "BUILD FAILED".
set -uo pipefail
TAG="${1:?tag}"; T="${2:-}"
mkdir -p ~/gcxw/bin/"$TAG"
L=~/gcxw/build-"$TAG".log
: > "$L"
STAMP=~/gcxw/.stamp-"$TAG"; touch "$STAMP"
case "$T" in
  tests*)
    N="${T#tests}"; N="${N#=}"; N="${N:-1}"
    for i in $(seq 1 "$N"); do
      timeout 1500 cargo test --release -p jdruby-gc 2>&1 | grep -E "^test result|FAILED|panicked|failures:|^error" -A4 | grep -vE "^--$" | head -40 >> "$L"
    done ;;
esac
cargo build --release 2>&1 | grep -E "^error" -A8 | head -60 >> "$L"
if [ -f "$CARGO_TARGET_DIR/release/jdruby" ] && [ "$CARGO_TARGET_DIR/release/jdruby" -nt "$STAMP" ]; then
  rm -f ~/gcxw/bin/"$TAG"/jdruby
  cp "$CARGO_TARGET_DIR/release/jdruby" ~/gcxw/bin/"$TAG"/jdruby
  echo "BIN $HOME/gcxw/bin/$TAG/jdruby $(md5sum < ~/gcxw/bin/"$TAG"/jdruby | cut -c1-8)" >> "$L"
else
  echo "BUILD FAILED (or binary unchanged)" >> "$L"
fi
