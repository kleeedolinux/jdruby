#!/usr/bin/env bash
# Startup / cold-code targets of ADR-0002 for one binary and tier.
#   bash crates/jdruby-interp/measure.sh <jdruby> <tier> [label]
# Prints wall seconds and max RSS (KB) per workload (best of 3 for the fast ones).
J="$1"; T="$2"; L="${3:-$T}"
export JDRUBY_TIER="$T"
GH=~/jdruby/gems-test/home
m() { # name, runs, command...
  local n="$1" k="$2"; shift 2
  local best=999999 rss=0
  for i in $(seq "$k"); do
    /usr/bin/time -f "%e %M" -o /tmp/cg6_time.$$ "$@" >/dev/null 2>/tmp/cg6_err.$$
    read t r < /tmp/cg6_time.$$
    if (( $(echo "$t < $best" | bc) )); then best=$t; rss=$r; fi
  done
  printf "%-6s %-16s %8.3f s %8d KB\n" "$L" "$n" "$best" "$rss"
}
m "-e 1" 3 "$J" -e 1
m "fib.rb" 3 "$J" bench/micro/fib.rb
m "require socket" 3 "$J" -e 'require "socket"'
m "gem env -O0" 1 env GEM_HOME=$GH GEM_PATH=$GH JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0 "$J" -O0 tests/gems/gem.rb env
m "gem env -O2" 1 env GEM_HOME=$GH GEM_PATH=$GH JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0 "$J" tests/gems/gem.rb env
rm -f /tmp/cg6_time.$$ /tmp/cg6_err.$$
