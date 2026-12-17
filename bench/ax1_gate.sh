#!/usr/bin/env bash
# ax1 gate on a frozen copy (from bench/yj8_gate.sh, own dirs ~/ax1w).
#   TAG=x W=all BIN=... bash bench/yj9_gate.sh
TAG=${TAG:-a}
M=${M:-}
W=${W:-all}
S0=$HOME/jdruby/ax1
F=$HOME/ax1w/frz-$TAG
rm -rf $F; mkdir -p $F
cp ${BIN:-$CARGO_TARGET_DIR/release/jdruby} $F/jdruby
cp -r lib tools tests bench crates $F/ 2>/dev/null
cp Cargo.toml Cargo.lock $F/ 2>/dev/null
cd $F || exit 1
B=$F/jdruby
md5sum $B | cut -c1-8
export JDRUBY_LIB=$F/lib
[ -n "$M" ] && export $M
has() { [ "$W" = all ] || echo ",$W," | grep -q ",$1,"; }
if has own; then
  bash bench/yj9_t.sh $B tests/lang/ax1_*.rb tests/lang/yj12_*.rb 2>&1 | grep -c '^OK' | sed 's/^/own OK /'
  bash bench/yj9_t.sh $B tests/lang/ax1_*.rb tests/lang/yj12_*.rb 2>&1 | grep -A8 '^FAIL' | head -40
fi
if has blocks; then
  echo "blocks $(SE=${SE:-1} bash bench/yj7_gate_blocks.sh $B 2>&1 | tail -1)"
fi
if has conform; then
  for t in 0 1 2; do echo "conform t$t $(cd $F && JDRUBY_TIER=$t python3 tools/conform.py --jobs 8 --impl $B --baseline tests/baseline.json --quiet --timeout 120 2>&1 | grep -A3 'FAIL\|TOTAL' | tr '\n' ' ')"; done
fi
if has stress; then
  for t in 1 2; do echo "stress t$t $(cd $F && JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t python3 tools/conform.py --jobs 8 --impl $B --baseline tests/baseline.json --quiet --timeout 120 2>&1 | grep TOTAL)"; done
fi
if has hcheck; then
  for t in 0 2; do echo "hash_check t$t $(cd $F && JDRUBY_HASH_CHECK=1 JDRUBY_TIER=$t python3 tools/conform.py --jobs 8 --impl $B --baseline tests/baseline.json --quiet --timeout 120 2>&1 | grep TOTAL)"; done
fi
if has stdlib; then
  bash tools/stdlib_test.sh $B --quiet > stdlib.log 2>&1
  echo "stdlib $(grep TOTAL stdlib.log) $(grep -aE '^  (fail|crash|timeout) ' stdlib.log | tr '\n' ' ')"
fi
if has native; then
  echo "native $(STRESS=1 bash tests/native/run.sh $B 2>&1 | tail -1)"
  echo "capi $(bash $S0/tests/capi/run.sh $B 2>&1 | tail -1)"
fi
if has cli; then
  echo "cli $(cd $S0 && timeout 3000 cargo test --release -p jdruby --test cli 2>&1 | grep -a 'test result' | tail -1)"
fi
if has rails; then
  for i in $(seq 1 ${RAILS_N:-1}); do
    JD=$B W=$F/rapp PORT=$((28700 + RANDOM % 100)) timeout 3000 bash tools/gem_rails_app.sh > rails_app.log 2>&1
    echo "rails_app $(grep -a 'fails:' rails_app.log | tail -1)"
  done
fi
if has crash; then
  echo "crash $(JD=$B LIBDIR=$F/lib OUT=$F/camp timeout 6000 bash tools/crash_campaign.sh app_flow ${CRASH_N:-80} 4 $M 2>&1 | grep -a 'bad of' | tail -1)"
fi
if has spec; then
  S=${SPECS:-"core/array core/enumerable core/range"}
  mkdir -p st/bin st/lib/jdruby; cp $B st/bin/jdruby; cp -r lib st/lib/jdruby/jdruby; ln -s ~/jdruby/stdlib-4.0 st/lib/jdruby/4.0
  JDRUBY_ARRAY_STRATEGIES=0 JDRUBY_ARRAY_SPARSE=0 JDRUBY_ARRAY_INJECT=0 python3 tools/rubyspec.py --impl "$F/st/bin/jdruby -O0" -j8 --timeout 180 --out spec_off.json $S > spec_off.log 2>&1
  python3 tools/rubyspec.py --impl "$F/st/bin/jdruby -O0" -j8 --timeout 180 --baseline spec_off.json --out spec.json $S > spec.log 2>&1
  echo "spec off $(grep -a TOTAL spec_off.log)"
  echo "spec on  $(grep -a TOTAL spec.log) $(grep -a -i -A6 'regress' spec.log | head -12 | tr '
' ' ')"
fi
echo GATE_DONE $TAG
