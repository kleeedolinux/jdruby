#!/usr/bin/env bash
# RSS decomposition (JDRUBY_MEM_STATS=1) of the memory benchmarks.
#   bash bench/gc/mem.sh <jdruby-binary> [extra env assignments...]
J="${1:?usage: mem.sh <binary> [VAR=val ...]}"
shift
for b in kernels/binary_trees micro/array_ops micro/hash_ops micro/string_build micro/alloc micro/fib; do
  echo "== $b"
  env "$@" JDRUBY_MEM_STATS=1 JDRUBY_GC_STATS=1 "$J" "bench/$b.rb" 2>&1 >/dev/null | grep -E "^JDMEM|JDGC wall|^JDGC: " | sed 's/alloc_objs.*live_mb/live_mb/; s/ext_mb.*peak_heap/ peak_heap/'
done
