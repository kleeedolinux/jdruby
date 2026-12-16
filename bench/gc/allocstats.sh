#!/usr/bin/env bash
# JDRUBY_ALLOC_STATS tables (rt18) for the GC benchmarks and the Rails boot.
#   bash bench/gc/allocstats.sh <binary> [out-dir]     (extra env passes through, e.g. JDRUBY_TIER=0)
# Rails boot = `bin/rails runner 1` in the app tools/gem_rails_app.sh builds
# (APP=..., default ~/jdruby/railsapp/app).
J="$1"; O="${2:-$HOME/jdruby/allocstats}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$O"
cd "$ROOT"
for b in bench/kernels/binary_trees.rb bench/micro/string_build.rb bench/micro/hash_ops.rb bench/micro/array_ops.rb; do
  n=$(basename "$b" .rb)
  JDRUBY_ALLOC_STATS=1 "$J" "$b" 2> "$O/$n.txt" > /dev/null
  echo "== $n"; grep -A60 "JDGC alloc stats" "$O/$n.txt"
done
APP="${APP:-$HOME/jdruby/railsapp/app}"
if [ -d "$APP" ]; then
  export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
  export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
  BIN="$(mktemp -d)"; ln -sf "$J" "$BIN/jdruby"
  ( cd "$APP" && PATH="$BIN:$PATH" JDRUBY_ALLOC_STATS=1 timeout 600 jdruby bin/rails runner 1 ) 2> "$O/rails_boot.txt" > /dev/null
  echo "== rails_boot"; grep -A60 "JDGC alloc stats" "$O/rails_boot.txt"
fi
