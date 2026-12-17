#!/usr/bin/env bash
# cpx5: run tests/lang/cpx5_*.rb (or the files given) under CRuby and JDRuby tiers 0/1/2,
# JIT_CALLS=2, GC stress; prints OK/DIFF per file and mode.
#   bash bench/cpx5_t.sh <jdruby bin> [files...]
B="${1:?bin}"; shift
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
REF="$HOME/jdruby/ref/bin/ruby"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
FILES="$*"; [ -n "$FILES" ] || FILES=$(ls "$SLOT"/tests/lang/cpx5_*.rb)
T=$(mktemp -d)
for f in $FILES; do
  timeout 120 "$REF" "$f" > "$T/ref" 2>&1
  for m in "JDRUBY_TIER=0" "JDRUBY_TIER=1" "JDRUBY_TIER=2" "JDRUBY_JIT_CALLS=2" "JDRUBY_TIER=1 JDRUBY_GC_STRESS=1" "JDRUBY_TIER=2 JDRUBY_GC_STRESS=1" "JDRUBY_BL_YIELD=0 JDRUBY_TIER=1" "JDRUBY_LEAF=0 JDRUBY_TIER=1" "JDRUBY_DISPATCH_DIRECT=0 JDRUBY_LEAF5=0 JDRUBY_TIER=2"; do
    env $m XDG_CACHE_HOME="$T/c" timeout 300 "$B" "$f" > "$T/out" 2>&1
    if cmp -s "$T/ref" "$T/out"; then echo "OK   $(basename "$f") $m"; else echo "DIFF $(basename "$f") $m"; diff "$T/ref" "$T/out" | head -8; fi
  done
done
rm -rf "$T"
