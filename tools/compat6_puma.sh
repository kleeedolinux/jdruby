#!/usr/bin/env bash
# compat6: puma v8.2.0's own test files, one process per file, CRuby (~/cmp1) vs jdruby $B.
# Uses the installed puma-8.2.0 gem (+ extension) from each side's gem home.
#   B=<jdruby> LIB=<lib> bash tools/compat6_puma.sh [test files...]   logs ~/compat6w/logs/puma/
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
LIB=${LIB:-$(cd "$(dirname "$0")/.." && pwd)/lib}
L=~/compat6w/logs/puma; mkdir -p $L
S=~/compat6w/src/puma
cd $S
FILES=${*:-$(ls test/test_*.rb)}
for f in $FILES; do
  n=$(basename $f .rb)
  if [ "${WHO:-both}" != jd ]; then
    GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout ${TMO:-600} ~/cmp1/ruby/bin/ruby -Itest $f --seed 7 > $L/$n.cruby.log 2>&1; rc1=$?
  fi
  GEM_HOME=${JDHOME:-~/compat6w/gems} GEM_PATH=${JDHOME:-~/compat6w/gems} JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout ${TMO:-600} $B -Itest $f --seed 7 > $L/$n.jdruby.log 2>&1; rc2=$?
  s1=$(grep -aE "^[0-9]+ (runs|tests)," $L/$n.cruby.log | tail -1)
  s2=$(grep -aE "^[0-9]+ (runs|tests)," $L/$n.jdruby.log | tail -1)
  echo "$n | cr rc=$rc1 $s1 | jd rc=$rc2 $s2"
done
