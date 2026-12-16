#!/usr/bin/env bash
# compat3: one zeitwerk test file under jdruby and CRuby. Args: test-file-glob [jdruby] [extra minitest args]
T=$1; JD=${2:-$CARGO_TARGET_DIR/release/jdruby}; shift 2 2>/dev/null
W=$(mktemp -d /tmp/compat3_z1.XXXX); cp -a ~/jdruby/ext/zeitwerk/. "$W/"; cd "$W" || exit 1
C="Dir['$T'].sort.each { |f| require File.expand_path(f) }"
echo "jdruby:"; GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$HOME/jdruby/compat3/lib:$HOME/jdruby/stdlib-4.0 timeout 300 "$JD" -Ilib -Itest -Itest/lib -Itest/support -e "$C" -- "$@" 2>&1 | grep -aE "runs|tests,|Failure:|Error:" -A3 | head -${N:-30}
echo "cruby:"; GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout 300 ~/cmp1/ruby/bin/ruby -Ilib -Itest -Itest/lib -Itest/support -e "$C" -- "$@" 2>&1 | grep -aE "runs|tests," | tail -2
cd /; rm -rf "$W"
