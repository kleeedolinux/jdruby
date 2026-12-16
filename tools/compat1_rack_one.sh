#!/usr/bin/env bash
# compat1: one rack spec file under jdruby, verbose, failures shown
B=${B:-$HOME/jdruby/compat1-bin4/jdruby}
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
W=$(mktemp -d /tmp/compat1_rack1.XXXX); cp -a ~/jdruby/ext/rack/. "$W/"; cd "$W" || exit 1
GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0 timeout ${TMO:-60} "$B" -Ilib -Itest "$1" -v > one.log 2>&1
echo "rc=$?"
if [ -n "$LAST" ]; then grep -a " = " one.log | tail -3; tail -3 one.log; fi
grep -aE "^\s+[0-9]+\) (Failure|Error)" -A${N:-6} one.log | cut -c1-220
cd /; rm -rf "$W"
