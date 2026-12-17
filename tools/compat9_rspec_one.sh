#!/usr/bin/env bash
# compat9: one rspec-core spec file (args after the binary) under jdruby $1 + lib $2, seed 7, -f d.
#   bash tools/compat9_rspec_one.sh <jdruby> <lib> <tmo> spec/rspec/core/formatters/snippet_extractor_spec.rb
# env PRE=<file>: required before rspec (e.g. tools/compat9_forkbt.rb); TL: lines of output kept.
B=$1; LIB=$2; TMO=$3; shift 3
R=~/compat6w/src/rspec
W=$(mktemp -d /tmp/compat9_ro.XXXX); cp -a $R/. $W/; cd $W/rspec-core || exit 1
INC="-I$W/rspec-core/lib -I$W/rspec-expectations/lib -I$W/rspec-mocks/lib -I$W/rspec-support/lib"
CODE="gem 'diff-lcs', '< 2.0'; ${PRE:+load '$PRE';} require 'rspec/core'; exit RSpec::Core::Runner.run(ARGV)"
GEM_HOME=~/compat8w/gems GEM_PATH=~/compat8w/gems JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout $TMO $B $INC -Ispec -e "$CODE" -- --seed 7 -f d "$@" 2>&1 | tail -${TL:-15}
echo "rc=${PIPESTATUS[0]}"
cd /; rm -rf $W
