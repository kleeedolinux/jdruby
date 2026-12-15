#!/usr/bin/env bash
# A Gemfile.lock pinning a real ffi release (1.17.2) must install without building ffi_c
# and `require "ffi"` must give the built-in FFI (lib/rubygems/defaults/operating_system.rb).
#   bash tests/gems/ffi_pinned.sh [jdruby]     (on the box) -> prints PASS/FAIL
set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JD="${1:-${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}}"
GT="${GT:-$HOME/jdruby/gems-test}"
H="$GT/home"
export GEM_HOME="$H" GEM_PATH="$H" GEMRC=/dev/null
export JDRUBY_LIB="$ROOT/lib:${STDLIB:-$HOME/jdruby/stdlib-4.0}"
W="$GT/ffi_pinned"
rm -rf "$W"; mkdir -p "$W"
cp "$ROOT/tests/gems/ffi_pinned/Gemfile" "$ROOT/tests/gems/ffi_pinned/Gemfile.lock" "$W/"
cd "$W" || exit 1
# a previous failed C build may have left the gem half-installed
rm -rf "$H"/gems/ffi-1.17.2 "$H"/specifications/ffi-1.17.2.gemspec "$H"/extensions/*/*/ffi-1.17.2
if ! timeout 600 "$JD" "$H/bin/bundle" install > install.log 2>&1; then
  tail -20 install.log; echo "FAIL bundle install"; exit 1
fi
out=$(timeout 120 "$JD" "$H/bin/bundle" exec "$JD" "$ROOT/tests/gems/ffi_pinned/smoke.rb" 2>&1)
echo "$out"
if [ "$out" = "$(printf '1.17.2\n5\nok')" ]; then echo PASS; else echo FAIL; exit 1; fi
