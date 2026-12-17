#!/usr/bin/env bash
# compat8: rspec-core own specs with -f d under jdruby $1 (seed 7) to find a hanging example.
#   bash tools/compat8_rspec_hang.sh <jdruby> <lib> <out.log> [timeout s]
B=$1; LIB=$2; OUT=$3; TMO=${4:-900}
R=~/compat6w/src/rspec
W=$(mktemp -d /tmp/compat8_rh.XXXX); cp -a $R/. $W/; cd $W/rspec-core || exit 1
INC="-I$W/rspec-core/lib -I$W/rspec-expectations/lib -I$W/rspec-mocks/lib -I$W/rspec-support/lib"
CODE="gem 'diff-lcs', '< 2.0'; require 'rspec/core'; exit RSpec::Core::Runner.run(ARGV + ['spec'])"
GEM_HOME=~/compat8w/gems GEM_PATH=~/compat8w/gems JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout $TMO $B $INC -Ispec -e "$CODE" -- --seed 7 -f d > "$OUT" 2>&1
echo "rc=$?"
cd /; rm -rf $W
