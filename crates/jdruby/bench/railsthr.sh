#!/usr/bin/env bash
# cg16: Rails smoke (tests/gems/rails.rb) wall, peak RSS, LLVM promotions and
# ok/fails per tier setting. Usage: railsthr.sh <binary> [runs] [setting...]
# setting: "base" or "A=1,B=2". Run from the repo root on the box.
B=${1:?binary}; N=${2:-3}; shift 2
SETS=${*:-base}
GT=$HOME/jdruby/gems-test
export GEM_SPEC_CACHE="$GT/spec-cache" GEMRC=/dev/null GEM_HOME="$GT/home" GEM_PATH="$GT/home"
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
SMOKE=$PWD/tests/gems/rails.rb
T=$(mktemp -d)
for s in $SETS; do
  e=""; [ "$s" != base ] && e=$(echo "$s" | tr , ' ')
  best=999999; rss=0
  for i in $(seq "$N"); do
    ( cd "$GT" && env $e JDRUBY_TIERLOG=1 /usr/bin/time -f "%e %M" -o "$T/t" "$B" -O0 -rrubygems "$SMOKE" > "$T/out" 2> "$T/err" )
    read w k < "$T/t"
    best=$(python3 -c "print(min($best, $w))"); rss=$k
  done
  ok=$(grep -c "^ok" "$T/out"); fails=$(grep "fails:" "$T/out" | tail -1)
  llvm=$(grep -c "jdruby tier" "$T/err")
  echo "$s: wall ${best}s rss $((rss / 1024)) MB ok $ok [$fails] tierlog-lines $llvm"
done
rm -rf "$T"
