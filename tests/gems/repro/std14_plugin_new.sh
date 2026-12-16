#!/usr/bin/env bash
# railties plugin_generator_test / plugin_test_runner_test: a freshly generated plugin's
# `bin/test` fails with NameError BukkitsTest::Bukkits.
#   JD=<jdruby> bash tests/gems/repro/std14_plugin_new.sh
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile"
W=/tmp/std14_plugin; rm -rf $W; mkdir -p $W; cd $W || exit 1
timeout 300 "$JD" -rbundler/setup "$HOME/jdruby/ext/rails/railties/exe/rails" plugin new bukkits --skip-bundle --skip-git > gen.log 2>&1; echo "gen rc=$?"
cd bukkits || { tail gen.log; exit 1; }
unset BUNDLE_GEMFILE
# as railties test/plugin_helpers.rb prepare_plugin
sed -i 's/"TODO[^"]*"/"http:\/\/example.com"/g' bukkits.gemspec
sed -i '/^gem "rails"/d' Gemfile; echo "gem \"rails\", path: \"$HOME/jdruby/ext/rails\"" >> Gemfile
timeout 300 "$JD" -S bundle install --local > bi.log 2>&1 || timeout 300 "$JD" "$GEM_HOME/bin/bundle" install --local > bi.log 2>&1; echo "bundle rc=$?"; tail -3 bi.log
grep -n "require" test/dummy/config/application.rb | head
export PATH="$(dirname "$JD"):$PATH"
timeout 300 "$JD" bin/test 2>&1 | tail -15
