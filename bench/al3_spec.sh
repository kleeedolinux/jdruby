#!/usr/bin/env bash
# al3: ruby/spec subset on binary $1 (env from $AL3_ENV), from the slot. bash bench/al3_spec.sh BIN TAG spec-dirs...
B=$1; TAG=$2; shift 2
S=$HOME/al3w/spec-$TAG; rm -rf $S; mkdir -p $S/st/bin $S/st/lib/jdruby
cp $B $S/st/bin/jdruby; cp -r $HOME/jdruby/al3/lib $S/st/lib/jdruby/jdruby; ln -s ~/jdruby/stdlib-4.0 $S/st/lib/jdruby/4.0
cd $HOME/jdruby/al3 || exit 1
env ${AL3_ENV:-} python3 tools/rubyspec.py --impl "$S/st/bin/jdruby -O0" -j${J:-8} --timeout 180 --out $S/spec.json "$@" > $S/spec.log 2>&1
grep -a TOTAL $S/spec.log
