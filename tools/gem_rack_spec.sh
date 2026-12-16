#!/usr/bin/env bash
# rack's own test suite (clone ~/jdruby/ext/rack at the installed tag) under jdruby and
# CRuby 4.0.9 (~/cmp1): one process for all spec_*.rb files; prints both summaries.
#   bash tools/gem_rack_spec.sh [jdruby]
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
S=~/jdruby/ext/rack
run() {
  local name=$1; shift
  W=$(mktemp -d /tmp/compat1_rack.XXXX); cp -a "$S/." "$W/"; cd "$W" || return
  timeout 900 "$@" -Ilib -Itest -e 'Dir["test/spec_*.rb"].sort.each { |f| require File.expand_path(f) }' > /tmp/compat1_rack_$name.log 2>&1
  echo "$name rc=$?: $(grep -aE '^[0-9]+ runs' /tmp/compat1_rack_$name.log | tail -1)"
  cd /; rm -rf "$W"
}
GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems run cruby ~/cmp1/ruby/bin/ruby
GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0 run jdruby "$B"
