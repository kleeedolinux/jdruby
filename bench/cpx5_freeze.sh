#!/usr/bin/env bash
# cpx3: freeze the slot (tree + binary) under ~/cpx3w/<tag> so later uploads do not disturb jobs.
#   bash bench/cpx3_freeze.sh <tag> [binary]      -> ~/cpx3w/<tag>/{bin/jdruby, tree...}
T="${1:?tag}"; B="${2:-$CARGO_TARGET_DIR/release/jdruby}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
D="$HOME/cpx5w/$T"; rm -rf "$D"; mkdir -p "$D/bin"
cp "$B" "$D/bin/jdruby"
for d in bench tools tests lib include; do [ -e "$SLOT/$d" ] && cp -r "$SLOT/$d" "$D/"; done
md5sum "$D/bin/jdruby"
