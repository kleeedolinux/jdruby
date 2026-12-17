#!/usr/bin/env bash
# cg30: heaptrack of a Rails boot (`rails runner nil`), peak consumers.
#   bash bench/cg30_heaptrack.sh <jdruby> <outdir> [VAR=val ...]
B="$1"; O="$2"; shift 2
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
A="$HOME/cg30sb/app-jd"
mkdir -p "$O"; rm -f "$O"/heaptrack.*
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
cd "$A/app" || exit 1
env "$@" heaptrack -o "$O/heaptrack" "$B" bin/rails runner 'nil' > "$O/run.log" 2>&1
F=$(ls "$O"/heaptrack.* | head -1)
heaptrack_print -f "$F" --print-peaks 1 --print-allocators 0 --print-temporary 0 --print-leaks 0 --peak-limit 40 --sub-peak-limit 4 > "$O/peaks.txt" 2>&1
rm -rf "$BIN"
