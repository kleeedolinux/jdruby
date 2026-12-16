#!/usr/bin/env bash
# compat3: every concurrent-ruby spec file alone under jdruby (60 s each): "file rc summary"
JD=${1:-$CARGO_TARGET_DIR/release/jdruby}
W=$(mktemp -d /tmp/compat3_cre.XXXX); cp -a ~/jdruby/ext/concurrent-ruby/. "$W/"; cd "$W" || exit 1
I="-Ilib -Ispec -Ilib/concurrent-ruby -Ilib/concurrent-ruby-edge"
export GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$(dirname "$JD")/lib:$HOME/jdruby/stdlib-4.0
for f in $(find spec -name '*_spec.rb' | sort); do
  timeout -s KILL 60 "$JD" $I -e "require 'rspec/core'; exit RSpec::Core::Runner.run(['$f'])" > o.txt 2>&1 < /dev/null
  echo "$f rc=$? $(grep -a 'examples,' o.txt | tail -1)"
done
cd /; rm -rf "$W"
