#!/usr/bin/env bash
# spec9 helper: tier-consistency rounds (same staged binary, 4 execution modes).
#   tools/spec9_tiers.sh <stage-name>     (run on the box from the slot checkout)
# Writes ~/jdruby/spec-runs/<stage>-t{0,1,2,j,b}.json (b: baseline JIT forced); compare with tools/spec9_tiers_cmp.py.
set -e
N=$1
B=$(bash tools/rubyspec_stage.sh "$N")
cp tools/rubyspec.py ~/jdruby/spec-runs/rubyspec9.py
cd ~/jdruby/spec-runs
S="language core/array core/string core/hash core/kernel core/integer core/float"
nohup bash -c "
python3 rubyspec9.py --impl 'env JDRUBY_TIER=0 $B -O0' --ref ref.json -j12 --timeout 120 --out $N-t0.json $S > $N-t0.log 2>&1
python3 rubyspec9.py --impl 'env JDRUBY_TIER=1 $B -O0' --ref ref.json -j12 --timeout 120 --out $N-t1.json $S > $N-t1.log 2>&1
python3 rubyspec9.py --impl 'env JDRUBY_TIER=2 $B -O0' --ref ref.json -j12 --timeout 120 --out $N-t2.json $S > $N-t2.log 2>&1
python3 rubyspec9.py --impl 'env JDRUBY_JIT_CALLS=2 JDRUBY_JIT_LOOPS=2 $B -O0' --ref ref.json -j12 --timeout 120 --out $N-tj.json $S > $N-tj.log 2>&1
python3 rubyspec9.py --impl 'env JDRUBY_BASELINE_CALLS=1 JDRUBY_BASELINE_LOOPS=1 $B -O0' --ref ref.json -j12 --timeout 120 --out $N-tb.json $S > $N-tb.log 2>&1
" > $N-tiers.log 2>&1 < /dev/null &
echo "started tiers $N pid $!"
