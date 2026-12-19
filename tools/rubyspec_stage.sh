#!/usr/bin/env bash
# Snapshot the current build into ~/jdruby/spec-runs/stage-<name> (installed
# layout: bin/jdruby, lib/jdruby/{jdruby,4.0}) so a long spec run is not
# disturbed by tools/box.sh re-extracting the slot checkout.
#   tools/rubyspec_stage.sh <name>     (run on the box from the slot checkout)
set -euo pipefail
N="${1:?name}"
D=~/jdruby/spec-runs/stage-$N
rm -rf "$D"; mkdir -p "$D/bin" "$D/lib/jdruby"
cp "$CARGO_TARGET_DIR/release/jdruby" "$D/bin/jdruby"
cp -r lib "$D/lib/jdruby/jdruby"
if [ -d "$CARGO_TARGET_DIR/release/jdruby-ext" ]; then cp -r "$CARGO_TARGET_DIR/release/jdruby-ext" "$D/lib/jdruby/"; fi
ln -s ~/jdruby/stdlib-4.0 "$D/lib/jdruby/4.0"
cp tools/rubyspec.py ~/jdruby/spec-runs/rubyspec.py
echo "$D/bin/jdruby"
