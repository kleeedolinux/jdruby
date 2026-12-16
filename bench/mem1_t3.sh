#!/usr/bin/env bash
# mem1: mimalloc options vs peak RSS (fib, loop_int) + wall
cd ~/jdruby/mem1 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
grep -rn "mimalloc" Cargo.toml crates/*/Cargo.toml | head -5
ls ~/.cargo/registry/src/*/ | grep -i mimalloc
hwm() { local s=$1; shift; local best=999999 bt=99; for i in 1 2 3 4 5; do o=$(env "$@" /usr/bin/time -f "%M %e" $B bench/micro/$s.rb 2>&1 >/dev/null | tail -1); v=${o% *}; t=${o#* }; [ "$v" -lt "$best" ] && best=$v; [ $(echo "$t < $bt" | bc) = 1 ] && bt=$t; done; echo "$s $best KB ${bt}s  $*"; }
for s in fib loop_int; do
hwm $s X=1
hwm $s JDRUBY_TIER=0
hwm $s MIMALLOC_ARENA_EAGER_COMMIT=0
hwm $s MIMALLOC_ARENA_EAGER_COMMIT=1
hwm $s MIMALLOC_ALLOW_LARGE_OS_PAGES=0
hwm $s MIMALLOC_ARENA_EAGER_COMMIT=0 JDRUBY_TIER=0
hwm $s JDRUBY_JIT_SERVER=0
done
