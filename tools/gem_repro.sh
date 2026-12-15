#!/usr/bin/env bash
# Run tests/gems/repro/<name>.rb under jdruby (-O0) and the reference, side by side.
#   tools/gem_repro.sh <name> [jdruby]     (runs on the box; GEM_HOME = the gem test home)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
F="$ROOT/tests/gems/repro/$1.rb"
JD="${2:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
echo "--- jdruby"; timeout 300 "$JD" -O0 "$F" 2>&1 | head -${LINES_MAX:-30}
echo "--- ref";    timeout 300 "$HOME/jdruby/ref/bin/ruby" "$F" 2>&1 | head -${LINES_MAX:-30}
