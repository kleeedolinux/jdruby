#!/usr/bin/env bash
# compat3: batch of gem suites (tools/gem_suite_compat2.sh) on a frozen binary, harness fixes
# per gem (tzinfo/i18n need Bundler loaded; concurrent-ruby needs its split lib dirs).
#   bash tools/compat3_ladder.sh <frozen jdruby> [gem ...] > log
export JD=$1; shift
export GEMLOG=${GEMLOG:-$HOME/jdruby/compat3-gems}
mkdir -p "$GEMLOG"
cd "$(dirname "$0")/.." || exit 1
G=$GEMLOG/gem_suite.sh; cp tools/gem_suite_compat2.sh "$G"  # private copy: slot re-uploads replace tools/
if [ -d "$(dirname "$JD")/lib" ]; then export ROOT_LIB=$(dirname "$JD")/lib; else export ROOT_LIB=$PWD/lib; fi
want() { [ $# -eq 0 ] && return 0; for w in $SEL; do [ "$w" = "$1" ] && return 0; done; return 1; }
SEL="$*"
one() { [ -z "$SEL" ] || want "$1" || return 0; bash $G "$@"; }
one zeitwerk https://github.com/fxn/zeitwerk v2.8.3 minitest "test/lib/**/test_*.rb" test/lib test/support
RREQ=-rbundler one tzinfo https://github.com/tzinfo/tzinfo v2.0.6 minitest "test/**/tc_*.rb"
RREQ=-rbundler/setup one i18n https://github.com/ruby-i18n/i18n v1.15.2 minitest "test/**/*_test.rb"
one thor https://github.com/rails/thor v1.5.0 rspec spec
one dry-struct https://github.com/dry-rb/dry-struct v1.8.1 rspec spec
one faraday https://github.com/lostisland/faraday v2.16.0 rspec spec
one mail https://github.com/mikel/mail 2.9.1 rspec spec
one concurrent-ruby https://github.com/ruby-concurrency/concurrent-ruby v1.3.8 rspec spec lib/concurrent-ruby lib/concurrent-ruby-edge
echo LADDER_DONE
