#!/usr/bin/env bash
# ruby-vips 2.3.0's own rspec suite (clone ~/jdruby/ext/ruby-vips at v2.3.0) under jdruby
# and CRuby 4.0.9 (~/cmp1); prints the rspec summary line of each.
#   bash tools/gem_vips_spec.sh [jdruby]
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
S=~/jdruby/ext/ruby-vips
W=$(mktemp -d /tmp/compat1_vips.XXXX); cp -a "$S/." "$W/"; cd "$W" || exit 1
GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout 600 ~/cmp1/ruby/bin/ruby -Ilib ~/cmp1/gems/bin/rspec 2>&1 > /tmp/compat1_vips_ref.log; echo "cruby: $(grep -E '^[0-9]+ examples' /tmp/compat1_vips_ref.log)"
rm -rf "$W"; W=$(mktemp -d /tmp/compat1_vips.XXXX); cp -a "$S/." "$W/"; cd "$W" || exit 1
GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0 timeout 900 "$B" -Ilib ~/jdruby/gems-test/home/bin/rspec > /tmp/compat1_vips_jd.log 2>&1; echo "jdruby: $(grep -E '^[0-9]+ examples' /tmp/compat1_vips_jd.log) rc=$?"
rm -rf "$W"
