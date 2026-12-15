#!/usr/bin/env bash
# std11's reproduction of the remembered-Hash dead-young-reference crash
# (actionview polymorphic_routes_test; 3/20 SEGV default, 2/20 abort under
# JDRUBY_GC_CHECK=1 before the Round 8 barrier fix).
#   bash bench/gc/repro/av_polymorphic.sh <binary> <runs> [VAR=val ...]
B="$1"; N="$2"; shift 2
S="$(cd "$(dirname "$0")/../../.." && pwd)"
export RAILS_SRC=$HOME/jdruby/ext/rails GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home
export BUNDLE_GEMFILE=$S/tests/gems/rails_suite/Gemfile JDRUBY_LIB=$S/lib:$HOME/jdruby/stdlib-4.0 PARALLEL_WORKERS=1 NO_FORK=1
cd "$RAILS_SRC/actionview" || exit 1
r=""
for i in $(seq "$N"); do
  env "$@" "$B" -Ilib -Itest test/activerecord/polymorphic_routes_test.rb >/dev/null 2>&1
  r="$r $?"
done
echo "$* :$r"
