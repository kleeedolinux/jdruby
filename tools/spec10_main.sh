#!/usr/bin/env bash
# spec10 helper: one main-set round on a staged build, in the background.
#   tools/spec10_main.sh <name> <main-baseline.json>
set -e
N=$1; BM=$2
B=$(bash tools/rubyspec_stage.sh "$N")
cp tools/rubyspec.py ~/jdruby/spec-runs/rubyspec10.py
cd ~/jdruby/spec-runs
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
nohup python3 rubyspec10.py --impl "$B -O0" --ref ref.json --baseline $BM -j12 --timeout 120 --out $N.json --rank 60 $S > $N.log 2>&1 < /dev/null &
echo "started main $N pid $!"
