#!/usr/bin/env bash
# compat3: run a gem's rspec suite under jdruby in documentation format with a timeout,
# print the last lines (shows the example that hangs). Args: gem [jdruby] [timeout] [seed]
N=$1; JD=${2:-$HOME/jdruby/compat3-bin6/jdruby}; T=${3:-120}; SEED=${4:-1}
W=$(mktemp -d /tmp/compat3_doc_$N.XXXX); cp -a ~/jdruby/ext/$N/. "$W/"; cd "$W" || exit 1
export GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$(dirname "$JD")/lib:$HOME/jdruby/stdlib-4.0
timeout -s KILL "$T" "$JD" -Ilib -Ispec -e "require 'rspec/core'; exit RSpec::Core::Runner.run(['spec', '--format', 'documentation', '--seed', '$SEED'])" > out.txt 2>&1
echo "rc=$?"
tail -${L:-12} out.txt
cd /; rm -rf "$W"
