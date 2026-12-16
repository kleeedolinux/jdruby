#!/usr/bin/env bash
# compat4: gem suites never run before (pure-Ruby ones; tools/gem_suite_compat2.sh per gem).
#   bash tools/compat4_ladder.sh <frozen jdruby> [gem ...] > log
export JD=$1; shift
export GEMLOG=${GEMLOG:-$HOME/jdruby/compat4-gems}
mkdir -p "$GEMLOG"
cd "$(dirname "$0")/.." || exit 1
G=$GEMLOG/gem_suite.sh; cp tools/gem_suite_compat2.sh "$G"
if [ -d "$(dirname "$JD")/lib" ]; then export ROOT_LIB=$(dirname "$JD")/lib; else export ROOT_LIB=$PWD/lib; fi
want() { [ $# -eq 0 ] && return 0; for w in $SEL; do [ "$w" = "$1" ] && return 0; done; return 1; }
SEL="$*"
one() { [ -z "$SEL" ] || want "$1" || return 0; bash $G "$@"; }
one rack https://github.com/rack/rack v3.2.9 minitest "test/spec_*.rb"
one rspec-expectations https://github.com/rspec/rspec-expectations v3.13.5 rspec spec
one rspec-mocks https://github.com/rspec/rspec-mocks v3.13.5 rspec spec
one rspec-core https://github.com/rspec/rspec-core v3.13.6 rspec spec
one rack-test https://github.com/rack/rack-test v2.2.0 minitest "spec/**/*_spec.rb"
echo LADDER_DONE
