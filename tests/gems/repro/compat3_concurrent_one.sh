#!/usr/bin/env bash
# compat3: one concurrent-ruby spec file under jdruby (documentation format, timeout) and CRuby
F=$1; JD=${2:-$CARGO_TARGET_DIR/release/jdruby}; T=${3:-120}
W=$(mktemp -d /tmp/compat3_cr.XXXX); cp -a ~/jdruby/ext/concurrent-ruby/. "$W/"; cd "$W" || exit 1
I="-Ilib -Ispec -Ilib/concurrent-ruby -Ilib/concurrent-ruby-edge"
C="require 'rspec/core'; exit RSpec::Core::Runner.run(['$F', '--format', 'documentation'])"
echo "jdruby:"; GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$HOME/jdruby/compat3/lib:$HOME/jdruby/stdlib-4.0 timeout -s KILL "$T" "$JD" $I -e "$C" > jd.txt 2>&1 < /dev/null; echo "rc=$?"; grep -a "examples," jd.txt; tail -${L:-6} jd.txt
echo "cruby:"; GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout -s KILL "$T" ~/cmp1/ruby/bin/ruby $I -e "$C" 2>&1 < /dev/null | grep -a "examples,"
cd /; rm -rf "$W"
