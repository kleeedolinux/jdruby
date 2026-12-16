#!/usr/bin/env bash
# rt19: P parallel rt18_fresh loops of N runs each with the aggressive repro
# settings; summary in ~/jdruby/rt19-out/<tag>.sum
#   bash bench/gc/rt19_loop.sh <tag> <P> <N> <binary> [env...]
TAG="$1"; P="$2"; N="$3"; export JD="$4"; shift 4
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$HOME/jdruby/rt19-out"; mkdir -p "$OUT"
for k in $(seq "$P"); do
  bash "$ROOT/bench/gc/rt18_fresh.sh" "$TAG-$k" "$N" "$@" > "$OUT/$TAG-$k.txt" 2>&1 &
done
wait
cat "$OUT/$TAG"-*.txt > "$OUT/$TAG.sum"
echo "done $TAG" >> "$OUT/$TAG.sum"
