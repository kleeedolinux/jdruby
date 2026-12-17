#!/usr/bin/env bash
# cg31: tier-0 micro timings, binaries interleaved, min of N user+sys seconds.
#   bash bench/cg31_micro.sh <rounds> <binA> <binB> [bench names...]
R="$1"; A="$2"; B="$3"; shift 3
D="$(cd "$(dirname "$0")" && pwd)/micro"
L="${*:-fib method_call ivar block_yield loop_int string_build hash_ops array_ops}"
for b in $L; do
  for bin in "$A" "$B"; do echo -n > "/tmp/cg31_mt_$$_$(basename "$(dirname "$bin")")"; done
  for r in $(seq 1 "$R"); do
    for bin in "$A" "$B"; do
      /usr/bin/time -o /tmp/cg31_mt_t_$$ -f "%U %S" env JDRUBY_TIER=0 timeout 300 "$bin" "$D/$b.rb" > /dev/null 2>&1
      t=$(tail -1 /tmp/cg31_mt_t_$$ | awk '{print $1 + $2}')
      echo "$t" >> "/tmp/cg31_mt_$$_$(basename "$(dirname "$bin")")"
    done
  done
  ma=$(sort -n "/tmp/cg31_mt_$$_$(basename "$(dirname "$A")")" | head -1); mb=$(sort -n "/tmp/cg31_mt_$$_$(basename "$(dirname "$B")")" | head -1)
  echo "$b A=$ma B=$mb"
done
rm -f /tmp/cg31_mt_$$_*
