#!/usr/bin/env bash
# mem1: where does the parent's tier-2 peak come from (fib)
cd ~/jdruby/mem1 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
hwm() { local best=999999; for i in 1 2 3; do v=$(env "$@" /usr/bin/time -f %M $B bench/micro/fib.rb 2>&1 >/dev/null | tail -1); [ "$v" -lt "$best" ] && best=$v; done; echo "$best KB  $*"; }
hwm X=1
hwm JDRUBY_TIER=0
hwm JDRUBY_TIER=1
hwm MIMALLOC_PURGE_DELAY=0
hwm JDRUBY_INTERP_MAIN=1
hwm MIMALLOC_ARENA_EAGER_COMMIT=0 MIMALLOC_ALLOW_LARGE_OS_PAGES=0
JDRUBY_MEM_STATS=1 $B bench/micro/fib.rb 2>&1 | tail -4
JDRUBY_MEM_STATS=1 JDRUBY_TIER=0 $B bench/micro/fib.rb 2>&1 | tail -4
grep -n "MEM_STATS" -r crates --include=*.rs | head -5
ps -o rss,cmd -C jdruby | head
