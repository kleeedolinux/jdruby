#!/usr/bin/env bash
# spec8 helper: stage the slot build as <name> and run a main-set round in the background.
#   tools/spec8_round.sh <name> <baseline.json> [wide]
set -e
N=$1; BASE=$2
B=$(bash tools/rubyspec_stage.sh "$N")
cp tools/rubyspec.py ~/jdruby/spec-runs/rubyspec8.py
cd ~/jdruby/spec-runs
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
if [ "$3" = wide ]; then
  nohup python3 rubyspec8.py --impl "$B -O0" --ref refw.json --baseline "$BASE" -j12 --timeout 120 --out "$N.json" --rank 60 $(cat wide.txt) > "$N.log" 2>&1 < /dev/null &
else
  nohup python3 rubyspec8.py --impl "$B -O0" --ref ref.json --baseline "$BASE" -j12 --timeout 120 --out "$N.json" --rank 100 $S > "$N.log" 2>&1 < /dev/null &
fi
echo "started $N pid $!"
