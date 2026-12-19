#!/usr/bin/env bash
# compat6: main + widened ruby/spec run of a FROZEN dir (tools/compat6_freeze.sh): stage = its
# binary + its lib (not the slot's), baseline = compat5's c5a runs.
#   bash tools/compat6_spec.sh <frozen dir> <tag>      (results ~/jdruby/spec-runs/<tag>{,w}.json)
F=$(realpath "$1") || exit 1
N=$2
D=~/jdruby/spec-runs/stage-$N
rm -rf "$D"; mkdir -p "$D/bin" "$D/lib/jdruby"
cp "$F/jdruby" "$D/bin/jdruby"
cp -r "$F/lib" "$D/lib/jdruby/jdruby"
if [ -d "$F/jdruby-ext" ]; then cp -r "$F/jdruby-ext" "$D/lib/jdruby/"; fi
ln -s ~/jdruby/stdlib-4.0 "$D/lib/jdruby/4.0"
B=$D/bin/jdruby
cd ~/jdruby/spec-runs || exit 1
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
W=$(cat wide.txt)
export JDRUBY_RE_CACHE=0
python3 "$F/tools/rubyspec.py" --impl "$B -O0" --ref ref.json --baseline c5a.json -j8 --timeout 120 --out $N.json --list $S > $N.log 2>&1
python3 "$F/tools/rubyspec.py" --impl "$B -O0" --ref refw.json --baseline c5aw.json -j8 --timeout 120 --out ${N}w.json --list $W > ${N}w.log 2>&1
echo DONE > $N.done
