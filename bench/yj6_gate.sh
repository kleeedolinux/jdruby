#!/usr/bin/env bash
# yj6 safety gate on a frozen copy. Usage (box, from slot ~/jdruby/yj6):
#   TAG=x M="JDRUBY_STACK_PROC=1 JDRUBY_STACK_PROC_CHECK=1" W=all bash bench/yj6_gate.sh
# Freezes binary + lib + tools + tests + bench into ~/yj6w/frz-$TAG, runs there.
TAG=${TAG:-a}
M=${M:-}
W=${W:-all}
F=$HOME/yj6w/frz-$TAG
rm -rf $F; mkdir -p $F
cp $CARGO_TARGET_DIR/release/jdruby $F/jdruby
cp -r lib tools tests bench crates $F/ 2>/dev/null
cp Cargo.toml Cargo.lock $F/ 2>/dev/null
cd $F || exit 1
B=$F/jdruby
[ -n "$M" ] && export $M
has() { [ "$W" = all ] || echo ",$W," | grep -q ",$1,"; }
if has blocks; then
  for t in bench/yj4_blocks_test.rb bench/yj5_blocks_test.rb bench/yj6_*.rb; do
    ~/jdruby/ref/bin/ruby $t > ref.txt 2>&1
    for tier in 0 1 2; do
      JDRUBY_TIER=$tier timeout 600 $B $t > o.txt 2>e.txt; rc=$?
      echo "blocks $(basename $t) t$tier rc=$rc diff=$(diff ref.txt o.txt | wc -l)"
    done
  done
fi
if has conform; then
  for t in 0 1 2; do echo "conform t$t $(cd ~/jdruby/yj6 && JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)"; done
fi
if has stress; then
  for t in 1 2; do echo "stress t$t $(cd ~/jdruby/yj6 && JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet 2>&1 | grep TOTAL)"; done
fi
if has stdlib; then
  bash tools/stdlib_test.sh $B --quiet > stdlib.log 2>&1
  echo "stdlib $(grep TOTAL stdlib.log) $(grep -aE '^  (fail|crash|timeout) ' stdlib.log | tr '\n' ' ')"
fi
if has native; then
  echo "native $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
  echo "capi $(bash ~/jdruby/yj6/tests/capi/run.sh $CARGO_TARGET_DIR/release/jdruby 2>&1 | tail -1)"
fi
if has rails; then
  for i in $(seq 1 ${RAILS_N:-1}); do
    JD=$B W=$F/rapp PORT=$((7600 + RANDOM % 300)) timeout 3000 bash tools/gem_rails_app.sh > rails_app.log 2>&1
    echo "rails_app $(grep -a 'fails:' rails_app.log | tail -1)"
  done
fi
if has crash; then
  # (the slot binary: mkmf in bundle install needs the include/ next to it)
  echo "crash $(JD=$CARGO_TARGET_DIR/release/jdruby LIBDIR=$F/lib OUT=$F/camp timeout 6000 bash tools/crash_campaign.sh app_flow ${CRASH_N:-80} 12 $M 2>&1 | grep -a 'bad of' | tail -1)"
fi
if has spec; then
  S="language core/proc core/kernel core/enumerator core/fiber core/thread core/method core/binding"
  mkdir -p st/bin st/lib/jdruby; cp $B st/bin/jdruby; cp -r lib st/lib/jdruby/jdruby; ln -s ~/jdruby/stdlib-4.0 st/lib/jdruby/4.0
  python3 tools/rubyspec.py --impl "$F/st/bin/jdruby -O0" -j8 --timeout 180 --out spec.json $S > spec.log 2>&1
  echo "spec $(grep -a TOTAL spec.log)"
fi
echo GATE_DONE $TAG
