#!/usr/bin/env bash
# cg17: Rails smoke (tests/gems/rails.rb) once with JDRUBY_STATS +
# JDRUBY_MEM_STATS: wall, peak RSS, ok/fails and the stats lines.
# Usage: memrails.sh <binary> [VAR=val...]   (run from the repo root on the box)
B=${1:?binary}; shift
GT=$HOME/jdruby/gems-test
export GEM_SPEC_CACHE="$GT/spec-cache" GEMRC=/dev/null GEM_HOME="$GT/home" GEM_PATH="$GT/home"
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
SMOKE=$PWD/tests/gems/rails.rb
T=$(mktemp -d)
( cd "$GT" && env "$@" JDRUBY_STATS=1 JDRUBY_MEM_STATS=1 /usr/bin/time -f "%e %M" -o "$T/t" "$B" -O0 -rrubygems "$SMOKE" > "$T/out" 2> "$T/err" )
read w k < "$T/t"
echo "wall ${w}s peak_rss $((k / 1024)) MB ok $(grep -c '^ok' "$T/out") [$(grep 'fails:' "$T/out" | tail -1)]"
grep -E "^(jdruby stats|JDMEM rss|JDMEM interp|JDMEM heaps)" "$T/err"
md5sum < "$T/out" | cut -c1-12
rm -rf "$T"
