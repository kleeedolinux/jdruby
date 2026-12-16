#!/usr/bin/env bash
# obj2: heaptrack a Rails boot / in-process load with the System-allocator build.
#   bash bench/obj2_heaptrack.sh <bin> boot|load [tag]
# Writes ~/jdruby/obj2-out/ht-<tag>.{zst,folded,txt}
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$1"; MODE="$2"; TAG="${3:-$MODE}"
APP="${APP:-$HOME/jdruby/obj1-rails/app}"
OUT=$HOME/jdruby/cg26-out
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"

if [ "$MODE" = boot ]; then ARGS="1"; else ARGS="$ROOT/bench/obj2_load.rb"; fi
rm -f $OUT/ht-$TAG.*
( cd "$APP" && PATH="$BIN:$PATH" timeout 900 heaptrack -o $OUT/ht-$TAG "$BIN/jdruby" bin/rails runner $ARGS > /dev/null 2>$OUT/ht-$TAG.err < /dev/null )
F=$(ls $OUT/ht-$TAG.*zst 2>/dev/null | head -1)
tail -3 $OUT/ht-$TAG.err
heaptrack_print -f "$F" --print-leaks 1 --print-peaks 0 --print-allocators 0 --print-temporary 0 --print-histogram 0 -n 60 -s 0 \
  --print-flamegraph $OUT/ht-$TAG.folded --flamegraph-cost-type leaked > $OUT/ht-$TAG.txt 2>&1
grep -E "total memory leaked|peak heap memory" $OUT/ht-$TAG.txt
python3 $ROOT/bench/obj2_fold.py $OUT/ht-$TAG.folded
