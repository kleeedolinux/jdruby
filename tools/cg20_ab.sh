#!/bin/bash
# cg20: best-of-N (CG20_RUNS, default 5) wall seconds of "$@"
n=${CG20_RUNS:-5}
b=999
for k in $(seq $n); do
  s=$(date +%s.%N); "$@" >/dev/null 2>&1; e=$(date +%s.%N)
  b=$(python3 -c "print(round(min($b, $e-$s),3))")
done
echo "$b"
