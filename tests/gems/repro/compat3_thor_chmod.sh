#!/usr/bin/env bash
# compat3: thor file_manipulation_spec alone, plus where FileUtils came from (jdruby vs CRuby)
JD=${1:-$CARGO_TARGET_DIR/release/jdruby}
W=$(mktemp -d /tmp/compat3_thor.XXXX); cp -a ~/jdruby/ext/thor/. "$W/"; cd "$W" || exit 1
C="require 'rspec/core'; at_exit { p FileUtils.method(:chmod).source_location, FileUtils.respond_to?(:chmod_R), \$LOADED_FEATURES.grep(/fileutils/) }; exit RSpec::Core::Runner.run(['spec/actions/file_manipulation_spec.rb'])"
GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$HOME/jdruby/compat3/lib:$HOME/jdruby/stdlib-4.0 timeout 300 "$JD" -Ilib -Ispec -e "$C" 2>&1 | grep -aE "examples|fileutils|true|false|chmod_R" | head
cd /; rm -rf "$W"
