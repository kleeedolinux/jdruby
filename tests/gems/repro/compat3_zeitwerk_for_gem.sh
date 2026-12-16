#!/usr/bin/env bash
# compat3: zeitwerk for_gem root file required through a relative $LOAD_PATH entry
JD=${1:-$CARGO_TARGET_DIR/release/jdruby}
W=$(mktemp -d /tmp/compat3_zfg.XXXX); cd "$W" || exit 1
mkdir -p lib/my_gem
printf '%s\n' '$l = Zeitwerk::Loader.for_gem' '$l.enable_reloading' '$l.setup' 'module MyGem' 'end' > lib/my_gem.rb
printf '%s\n' 'module MyGem; class Foo; end; end' > lib/my_gem/foo.rb
C='require "zeitwerk"; $LOAD_PATH.push("lib"); r = require("my_gem"); p r, defined?(MyGem), MyGem::Foo, $LOADED_FEATURES.last(2).map { File.basename(_1) }'
echo "jdruby:"; GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$HOME/jdruby/compat3/lib:$HOME/jdruby/stdlib-4.0 "$JD" -I ~/jdruby/ext/zeitwerk/lib -e "$C" 2>&1 | tail -5
echo "cruby:"; GEM_HOME=~/cmp1/gems ~/cmp1/ruby/bin/ruby -I ~/jdruby/ext/zeitwerk/lib -e "$C" 2>&1 | tail -5
cd /; rm -rf "$W"
