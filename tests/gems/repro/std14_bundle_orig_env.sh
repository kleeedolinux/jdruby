#!/usr/bin/env bash
# Bundler original env through `bundle exec` (railties generator tests: bundle exec rails plugin new
# -> generator runs `bundle install` under Bundler.with_original_env).
#   bash tests/gems/repro/std14_bundle_orig_env.sh <ruby binary>
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
RB="$1"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile"
B=$(mktemp -d); ln -sf "$RB" "$B/ruby"; ln -sf "$RB" "$B/jdruby"
printf '#!/bin/sh\nexec "%s" "%s/bin/bundle" "$@"\n' "$RB" "$GEM_HOME" > "$B/bundle"; chmod +x "$B/bundle"
export PATH="$B:$PATH"
cd "$HOME/jdruby/ext/rails/railties" || exit 1
S='require "bundler"; o = Bundler.original_env["BUNDLE_GEMFILE"]; Bundler.with_original_env { puts "orig=#{o.inspect} child=#{`env`[/^BUNDLE_GEMFILE=.*/].inspect}" }'
RUBYOPT=-rbundler/setup "$RB" -e "system('bundle', 'exec', '$RB', '-e', %q{$S})"
rm -rf "$B"
