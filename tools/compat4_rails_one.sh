#!/usr/bin/env bash
# compat4: run one Rails component test file like tools/gem_rails_suite.sh does.
#   bash tools/compat4_rails_one.sh <jdruby|ruby> <component> <file> [extra args]
# jdruby uses $JD (default the slot binary); ruby = ~/cmp1/ruby with ~/cmp1/gems.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WHO=$1; C=$2; F=$3; shift 3
RAILS_SRC="${RAILS_SRC:-$HOME/jdruby/ext/rails}"
export RAILS_SRC BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile" PARALLEL_WORKERS=1 NO_FORK=1
cd "$RAILS_SRC/$C" || exit 2
if [ "$WHO" = ruby ]; then
  export GEM_HOME=$HOME/cmp1/gems GEM_PATH=$HOME/cmp1/gems
  exec timeout -k 5 "${TMO:-300}" "$HOME/cmp1/ruby/bin/ruby" -Ilib -Itest "$F" "$@"
fi
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
exec timeout -k 5 "${TMO:-300}" "$JD" ${PRE:-} -Ilib -Itest "$F" "$@"
