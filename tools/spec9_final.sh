#!/usr/bin/env bash
# spec9 helper: final rounds on one staged build, sequentially in the background:
# main set (--baseline), widened set (--baseline), 5% stress across tiers 0/1/2.
#   tools/spec9_final.sh <name> <main-baseline.json> <wide-baseline.json>
set -e
N=$1; BM=$2; BW=$3
B=$(bash tools/rubyspec_stage.sh "$N")
cp tools/rubyspec.py ~/jdruby/spec-runs/rubyspec9.py
cd ~/jdruby/spec-runs
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
nohup bash -c "
python3 rubyspec9.py --impl '$B -O0' --ref ref.json --baseline $BM -j12 --timeout 120 --out $N.json --rank 40 $S > $N.log 2>&1
python3 rubyspec9.py --impl '$B -O0' --ref refw.json --baseline $BW -j12 --timeout 120 --out ${N}w.json --rank 60 \$(cat wide.txt) > ${N}w.log 2>&1
python3 rubyspec9.py --impl '$B -O0' --stress 5 --seed 9151 --tiers 0,1,2 -j12 --timeout 120 --out ${N}s.json $S > ${N}s.log 2>&1
" > $N-final.log 2>&1 < /dev/null &
echo "started final $N pid $!"
