#!/usr/bin/env bash
# compat1: fresh main + widened ruby/spec run on a frozen stage (run on box from slot).
N=${1:-c1a}
B=$(bash tools/rubyspec_stage.sh $N)
[ -n "$SRC_BIN" ] && cp "$SRC_BIN" "$B"
cd ~/jdruby/spec-runs
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
W=$(cat wide.txt)
export JDRUBY_RE_CACHE=0
python3 rubyspec.py --impl "$B -O0" --ref ref.json --baseline s10f.json -j8 --timeout 120 --out $N.json --list $S > $N.log 2>&1
python3 rubyspec.py --impl "$B -O0" --ref refw.json --baseline s10fw.json -j8 --timeout 120 --out ${N}w.json --list $W > ${N}w.log 2>&1
echo DONE > $N.done
