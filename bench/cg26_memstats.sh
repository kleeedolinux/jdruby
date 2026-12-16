#!/usr/bin/env bash
# cg26: JDRUBY_MEM_STATS after an in-process Rails load (rails runner + bench/obj2_load.rb).
#   bash bench/cg26_memstats.sh <jdruby binary> [requests] [extra env...]
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$1"; N="${2:-1800}"; shift 2
APP="${APP:-/tmp/cg26_app/app}"
BIN="$(mktemp -d /tmp/cg26_msbin.XXXX)"; ln -sf "$B" "$BIN/jdruby"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
cd "$APP" && env PATH="$BIN:$PATH" JDRUBY_MEM_STATS=1 OBJ2_N="$N" "$@" timeout 900 "$BIN/jdruby" bin/rails runner "$ROOT/bench/obj2_load.rb" < /dev/null 2>&1 | grep -E "JDMEM|obj2_load" | cut -c1-1500
echo "rc=${PIPESTATUS[0]}"
rm -rf "$BIN"
