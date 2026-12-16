#!/usr/bin/env bash
# Run one Rails component test file verbosely under jdruby with the suite environment
# (as tools/gem_rails_suite.sh does), for debugging a single file:
#   bash tests/gems/rails_suite/run1.sh <component> <test file> [seconds] [extra test args...]
# env: JD (binary), RUBYOPT passes through.
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
C="$1"; F="$2"; T="${3:-120}"; shift 3 2>/dev/null || shift $#
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
export RAILS_SRC="${RAILS_SRC:-$HOME/jdruby/ext/rails}"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile" JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
export PARALLEL_WORKERS=1 NO_FORK=1
cd "$RAILS_SRC/$C" || exit 1
timeout -s KILL "$T" "$JD" -Itest -Ilib "$F" -v "$@"
echo "rc=$?"
