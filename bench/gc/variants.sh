#!/usr/bin/env bash
# Run bench/gc/bundler_loop.sh once per env variant, all variants in parallel,
# each in its own copy of the app (bisecting heap-confusion bugs).
#   bench/gc/variants.sh <binary> <n> "<NAME=V NAME=V>" "<...>" ...
# Logs: ~/jdruby/rt10-runs/var-<k>.log (first line = the variant).
set -u
JD="$1"; N="$2"; shift 2
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SRC="$HOME/jdruby/railsnew-rt10/demo-minimal"
k=0
for v in "$@"; do
  k=$((k+1)); app="$HOME/jdruby/railsnew-rt10/var-$k"; rm -rf "$app"; cp -r "$SRC" "$app"
  ( echo "variant: $v"; env $v LOG=/tmp/rt10-var$k bash "$ROOT/bench/gc/bundler_loop.sh" "$JD" "$N" "$app" ) > "$HOME/jdruby/rt10-runs/var-$k.log" 2>&1 &
done
wait
for i in $(seq $k); do head -1 "$HOME/jdruby/rt10-runs/var-$i.log"; tail -1 "$HOME/jdruby/rt10-runs/var-$i.log"; done
