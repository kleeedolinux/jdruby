#!/usr/bin/env bash
# compat2: run a batch of gem suites (tools/gem_suite_compat2.sh) on a frozen binary.
#   bash tools/compat2_ladder.sh <frozen jdruby> > log
export JD=$1
cd "$(dirname "$0")/.." || exit 1
G=tools/gem_suite_compat2.sh
bash $G zeitwerk https://github.com/fxn/zeitwerk v2.8.3 minitest "test/lib/**/test_*.rb" test/lib test/support
bash $G tzinfo https://github.com/tzinfo/tzinfo v2.0.6 minitest "test/**/tc_*.rb"
bash $G i18n https://github.com/ruby-i18n/i18n v1.15.2 minitest "test/**/*_test.rb"
bash $G thor https://github.com/rails/thor v1.5.0 rspec spec
bash $G dry-struct https://github.com/dry-rb/dry-struct v1.8.1 rspec spec
bash $G faraday https://github.com/lostisland/faraday v2.16.0 rspec spec
bash $G mail https://github.com/mikel/mail 2.9.1 rspec spec
bash $G concurrent-ruby https://github.com/ruby-concurrency/concurrent-ruby v1.3.8 rspec spec
echo LADDER_DONE
