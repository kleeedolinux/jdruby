#!/usr/bin/env bash
# compat6: rspec monorepo (tag rspec-core-v3.13.7, ~/compat6w/src/rspec) component specs, CRuby vs jdruby.
# All four libs from the checkout (-I), so both sides run identical rspec code.
#   B=<jdruby> LIB=<lib> bash tools/compat6_rspecmono.sh [component...] [-- rspec args]
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
LIB=${LIB:-$(cd "$(dirname "$0")/.." && pwd)/lib}
L=~/compat6w/logs/rspec; mkdir -p $L
R=~/compat6w/src/rspec
COMPS=""; while [ $# -gt 0 ] && [ "$1" != -- ]; do COMPS="$COMPS $1"; shift; done; [ "$1" = -- ] && shift
INC="-I$R/rspec-core/lib -I$R/rspec-expectations/lib -I$R/rspec-mocks/lib -I$R/rspec-support/lib"
CODE="gem 'diff-lcs', '< 2.0'; require 'rspec/core'; exit RSpec::Core::Runner.run(ARGV + ['spec'])"
for c in ${COMPS:-rspec-support rspec-expectations rspec-mocks rspec-core}; do
  W=$(mktemp -d /tmp/compat6_rm.XXXX); cp -a $R/. $W/; cd $W/$c
  if [ "${WHO:-both}" != jd ]; then
    GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout ${TMO:-1200} ~/cmp1/ruby/bin/ruby $INC -Ispec -e "$CODE" -- --seed ${SEED:-7} "$@" > $L/$c.cruby.log 2>&1; rc1=$?
  fi
  cd /; rm -rf $W; W=$(mktemp -d /tmp/compat6_rm.XXXX); cp -a $R/. $W/; cd $W/$c
  INC2=$(echo $INC | sed "s#$R#$W#g")
  GEM_HOME=${JDHOME:-~/compat6w/gems} GEM_PATH=${JDHOME:-~/compat6w/gems} JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout ${TMO:-1200} $B $INC2 -Ispec -e "$CODE" -- --seed ${SEED:-7} "$@" > $L/$c.jdruby.log 2>&1; rc2=$?
  cd /; rm -rf $W
  echo "$c | cr rc=$rc1 $(grep -aE '^[0-9]+ examples?' $L/$c.cruby.log | tail -1) | jd rc=$rc2 $(grep -aE '^[0-9]+ examples?' $L/$c.jdruby.log | tail -1)"
done
