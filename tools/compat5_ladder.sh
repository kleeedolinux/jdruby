#!/usr/bin/env bash
# compat5: gem suites never run before (task 5), CRuby vs JDRuby, through gem_suite_compat2.sh.
#   bash tools/compat5_ladder.sh <frozen jdruby> [gem ...] > log      (logs in $GEMLOG)
# C-extension gems: the clone's lib/ has no compiled .so; `require` falls through to the
# installed gem of each side (~/cmp1/gems for CRuby, ~/jdruby/gems-test/home for JDRuby,
# built through our C API), so both run the clone's Ruby code + their own built extension.
export JD=$1; shift
export GEMLOG=${GEMLOG:-$HOME/jdruby/compat5-logs/gems}
mkdir -p "$GEMLOG"
cd "$(dirname "$0")/.." || exit 1
G=$GEMLOG/gem_suite.sh; cp tools/gem_suite_compat2.sh "$G"
# CRuby side: also its own gem dir (bundled gems: test-unit for rake, minitest 6, ...);
# GEM_PATH=~/cmp1/gems alone hid them (rake "cannot load such file -- test/unit")
sed -i 's|GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems run cruby|GEM_HOME=~/cmp1/gems GEM_PATH=$HOME/cmp1/gems:$HOME/cmp1/ruby/lib/ruby/gems/4.0.0 run cruby|' "$G"
if [ -d "$(dirname "$JD")/lib" ]; then export ROOT_LIB=$(dirname "$JD")/lib; else export ROOT_LIB=$PWD/lib; fi
SEL="$*"
want() { [ -z "$SEL" ] && return 0; for w in $SEL; do [ "$w" = "$1" ] && return 0; done; return 1; }
one() { want "$1" || return 0; bash $G "$@"; }
one bcrypt https://github.com/bcrypt-ruby/bcrypt-ruby v3.1.22 rspec spec
one msgpack https://github.com/msgpack/msgpack-ruby v1.8.7 rspec spec
one oj https://github.com/ohler55/oj v3.17.8 minitest "test/test_*.rb" test
one nio4r https://github.com/socketry/nio4r v2.7.5 rspec spec
one rake https://github.com/ruby/rake v13.3.1 minitest "test/test_*.rb" test
one minitest https://github.com/minitest/minitest v6.1.0 minitest "test/minitest/test_*.rb" test
one sinatra https://github.com/sinatra/sinatra v4.2.2 minitest "test/*_test.rb" test
one dry-types https://github.com/dry-rb/dry-types v1.9.2 rspec spec
one rspec-support https://github.com/rspec/rspec-support v3.13.8 rspec spec
one rspec-core https://github.com/rspec/rspec-core v3.13.7 rspec spec
one rspec-expectations https://github.com/rspec/rspec-expectations v3.13.6 rspec spec
one rspec-mocks https://github.com/rspec/rspec-mocks v3.13.9 rspec spec
one json https://github.com/ruby/json v3.3.1 minitest "test/json/*_test.rb" test/json
one sqlite3 https://github.com/sparklemotion/sqlite3-ruby v2.10.2 minitest "test/test_*.rb" test
one bootsnap https://github.com/rails/bootsnap v1.27.0 minitest "test/**/*_test.rb" test
one puma https://github.com/puma/puma v8.2.0 minitest "test/test_*.rb" test
one nokogiri https://github.com/sparklemotion/nokogiri v1.19.7 minitest "test/**/test_*.rb" test
echo LADDER_DONE
