#!/usr/bin/env bash
# rt24: freeze the uploaded tree + current release binary as <tag> and start
# the gate on it from the frozen copy (nohup).
#   bash bench/gc/rt24_start_gate.sh <tag> [railsnew_runs] [VAR=val ...]
T="${1:?tag}"; N="${2:-20}"; shift 2 2>/dev/null || shift
S="$HOME/jdruby/rt24-$T"
rm -rf "$S"; cp -r "$HOME/jdruby/rt24" "$S"
mkdir -p "$HOME/jdruby/rt24-bin/$T"
cp "$CARGO_TARGET_DIR/release/jdruby" "$HOME/jdruby/rt24-bin/$T/jdruby"
md5sum "$HOME/jdruby/rt24-bin/$T/jdruby"
cd "$S" || exit 1
nohup bash bench/gc/rt24_gate.sh "$HOME/jdruby/rt24-out/gate-$T" "$HOME/jdruby/rt24-bin/$T/jdruby" "$N" "$@" >/dev/null 2>&1 </dev/null &
echo "gate started for $T"
