#!/usr/bin/env bash
# gcx4: quick peak-RSS / time check of the large-buffer benchmarks, default vs
# JDRUBY_GC_YASSIST=0, off the lane (RSS is load-independent; times are not).
#   bash bench/gc/gcx4_quick.sh <jdruby binary>
B="$1"
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
for f in micro/array_sparse micro/array_ops micro/string_build micro/hash_ops kernels/binary_trees micro/array_float_dot micro/array_fixnum_sum; do
  for v in "X=1" "JDRUBY_GC_YASSIST=0"; do
    printf '%-26s %-22s ' "$f" "$v"
    env $v /usr/bin/time -f "rss=%MKB t=%es" "$B" bench/$f.rb 2>&1 | tail -1
  done
done
env JDRUBY_GC_STATS=1 "$B" bench/micro/array_sparse.rb 2>&1 | grep -E "^JDGC: |pauses all" | cut -c1-240
