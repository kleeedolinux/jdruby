#!/usr/bin/env bash
# compat5: full concurrent-ruby suite under jdruby ($1) or CRuby ($1=cruby), log in $2.
# With JD_STACKS=1, after $3 s (default 400) dumps all thread stacks with gdb before killing.
JD=$1; LOG=$2; LIM=${3:-1500}
W=$(mktemp -d /tmp/compat5_cr.XXXX); cp -a ~/jdruby/ext/concurrent-ruby/. "$W/"; cd "$W" || exit 1
I="-Ilib -Ispec -Ilib/concurrent-ruby -Ilib/concurrent-ruby-edge"
SEED=${SEED:-1}
if [ "$JD" = cruby ]; then
  export GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems
  timeout -s KILL $LIM ~/cmp1/ruby/bin/ruby $I -e "require 'rspec/core'; exit RSpec::Core::Runner.run(['spec', '--seed', '$SEED'])" > "$LOG" 2>&1 < /dev/null
  echo "rc=$?" >> "$LOG"
else
  export GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$(dirname "$JD")/lib:$HOME/jdruby/stdlib-4.0
  "$JD" $I -e "require 'rspec/core'; exit RSpec::Core::Runner.run(['spec', '--seed', '$SEED', '-f', 'd', *ENV['C5_RSPEC_ARGS'].to_s.split])" > "$LOG" 2>&1 < /dev/null &
  P=$!
  for i in $(seq 1 $LIM); do kill -0 $P 2>/dev/null || break; sleep 1; done
  if kill -0 $P 2>/dev/null; then
    echo "HUNG after $LIM s" >> "$LOG"
    timeout 120 gdb -q -batch -p $P -ex "thread apply all bt 30" > "$LOG.gdb" 2>&1
    kill -9 $P
  fi
  wait $P; echo "rc=$?" >> "$LOG"
fi
cd /; rm -rf "$W"
