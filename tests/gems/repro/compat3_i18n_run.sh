#!/usr/bin/env bash
# compat3: i18n suite under jdruby (bundler/setup like the ladder), print the tail and rc
JD=${1:-$HOME/jdruby/compat3-bin6/jdruby}
W=$(mktemp -d /tmp/compat3_i18n.XXXX); cp -a ~/jdruby/ext/i18n/. "$W/"; cd "$W" || exit 1
export GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$(dirname "$JD")/lib:$HOME/jdruby/stdlib-4.0
timeout 600 "$JD" -Ilib -Itest -rbundler/setup -e 'Dir["test/**/*_test.rb"].sort.each { |f| require File.expand_path(f) }' > out.txt 2>&1
echo "rc=$?"
grep -av "warning:" out.txt | tail -${N:-15}
cd /; rm -rf "$W"
