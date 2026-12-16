#!/usr/bin/env bash
# compat6: run rspec args inside a copy of ~/jdruby/ext/<gem> on CRuby (~/cmp1) and/or jdruby.
#   WHO=jd|cr|both B=<jdruby> bash tools/compat6_rspec.sh <gem> <rspec args...>
G=$1; shift
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
LIB=${LIB:-$(cd "$(dirname "$0")/.." && pwd)/lib}
W=$(mktemp -d /tmp/compat6_rs.XXXX); cp -a ~/jdruby/ext/$G/. $W/; cd $W
CODE="require 'rspec/core'; exit RSpec::Core::Runner.run(ARGV)"
if [ "${WHO:-both}" != jd ]; then
  echo "== cruby"; GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout ${TMO:-600} ~/cmp1/ruby/bin/ruby -Ilib -Ispec -e "$CODE" "$@" 2>&1 | tail -${TL:-30}
fi
if [ "${WHO:-both}" != cr ]; then
  echo "== jdruby"; GEM_HOME=${JDHOME:-~/compat6w/gems} GEM_PATH=${JDHOME:-~/compat6w/gems} JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout ${TMO:-600} $B -Ilib -Ispec -e "$CODE" "$@" 2>&1 | tail -${TL:-30}
fi
cd /; rm -rf $W
