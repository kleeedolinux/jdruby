#!/usr/bin/env bash
# Peak RSS (MB) and wall time (s), best of 3, jdruby vs reference CRuby+YJIT.
#   bash tools/main_memtab.sh <jdruby binary>
B="$1"; R="$HOME/jdruby/ref/bin/ruby"
m() {
  local best=999999999 bt=0 o k t i
  for i in 1 2 3; do
    /usr/bin/time -o /tmp/main_memtab.$$ -f '%M %e' "$@" >/dev/null 2>/dev/null
    o="$(tail -1 /tmp/main_memtab.$$)"
    k="${o%% *}"; t="${o##* }"
    case "$k" in ''|*[!0-9]*) continue ;; esac
    if [ "$k" -lt "$best" ]; then best="$k"; bt="$t"; fi
  done
  echo "$((best / 1024)) MB ${bt}s"
}
for f in micro/fib micro/loop_int micro/method_call micro/alloc micro/string_build micro/hash_ops micro/array_ops kernels/mandelbrot kernels/nbody kernels/binary_trees; do
  echo "$f: jd $(m "$B" "bench/$f.rb") | yjit $(m "$R" --yjit "bench/$f.rb")"
done
echo "-e 1: jd $(m "$B" -e 1) | cruby $(m "$R" -e 1)"
uptime
