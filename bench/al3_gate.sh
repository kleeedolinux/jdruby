#!/usr/bin/env bash
# al3 gate (copy of bench/al2_gate.sh) on a frozen copy (copy of bench/yj10_gate.sh, own dirs ~/al2w).
#   TAG=x W=all BIN=... bash bench/yj9_gate.sh
TAG=${TAG:-a}
M=${M:-}
W=${W:-all}
S0_SLOT=$HOME/jdruby/al3
F=$HOME/al3w/frz-$TAG
rm -rf $F; mkdir -p $F
cp ${BIN:-$CARGO_TARGET_DIR/release/jdruby} $F/jdruby
cp -r lib tools tests bench crates include $F/ 2>/dev/null
cp Cargo.toml Cargo.lock $F/ 2>/dev/null
cd $F || exit 1
S0=$F
B=$F/jdruby
md5sum $B | cut -c1-8
export JDRUBY_LIB=$F/lib
[ -n "$M" ] && export $M
has() { [ "$W" = all ] || echo ",$W," | grep -q ",$1,"; }
if has own; then
  bash bench/yj9_t.sh $B tests/lang/al3_*.rb 2>&1 | grep -c '^OK' | sed 's/^/own OK /'
  bash bench/yj9_t.sh $B tests/lang/al3_*.rb 2>&1 | grep -A8 '^FAIL' | head -40
fi
if has blocks; then
  echo "blocks $(SE=${SE:-1} bash bench/yj7_gate_blocks.sh $B 2>&1 | tail -1)"
fi
if has conform; then
  for t in 0 1 2; do echo "conform t$t $(cd $S0 && JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep -A3 'FAIL\|TOTAL' | tr '\n' ' ')"; done
fi
if has stress; then
  for t in 1 2; do echo "stress t$t $(cd $S0 && JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"; done
fi
if has lazy; then
  echo "conform lazy2+check $(cd $S0 && JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"
fi
if has cache; then
  # HIR cache: cold, warm, then every cache file truncated (must fall back to lowering)
  C=$F/hcache; rm -rf $C; mkdir -p $C
  for st in cold warm; do echo "cache $st $(cd $S0 && XDG_CACHE_HOME=$C JDRUBY_TIER=2 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"; done
  echo "cache files $(find $C -type f | wc -l)"
  find $C -type f | while read -r x; do head -c 37 "$x" > "$x.t" && mv "$x.t" "$x"; done
  echo "cache truncated $(cd $S0 && XDG_CACHE_HOME=$C JDRUBY_TIER=2 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"
  echo "cache other-switch $(cd $S0 && XDG_CACHE_HOME=$C JDRUBY_SPLAT_LEAD=0 JDRUBY_INTERP_FROZEN=0 JDRUBY_LIT_FREEZE=0 JDRUBY_TIER=2 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"
fi
if has hcheck; then
  for t in 0 2; do echo "hash_check t$t $(cd $S0 && JDRUBY_HASH_CHECK=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --jobs 8 --timeout 120 2>&1 | grep TOTAL)"; done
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
  echo "cli $(cd $S0 && CARGO_TARGET_DIR=$HOME/jdruby/target-al3cli timeout 3000 cargo test --release -p jdruby --test cli 2>&1 | grep -a 'test result' | tail -1)"
fi
if has rails; then
  for i in $(seq 1 ${RAILS_N:-1}); do
    JD=$B W=$F/rapp PORT=$((28960 + RANDOM % 30)) timeout 3000 bash tools/gem_rails_app.sh > rails_app.log 2>&1
    echo "rails_app $(grep -a 'fails:' rails_app.log | tail -1)"
  done
fi
if has crash; then
  echo "crash $(JD=$B LIBDIR=$F/lib OUT=$F/camp timeout 6000 bash tools/crash_campaign.sh app_flow ${CRASH_N:-80} 4 $M 2>&1 | grep -a 'bad of' | tail -1)"
fi
if has spec; then
  S=${SPECS:-"language core/array core/string core/hash core/symbol core/kernel core/proc core/method core/matchdata core/regexp core/struct core/time core/marshal core/rational core/complex core/enumerator"}
  mkdir -p st/bin st/lib/jdruby; cp $B st/bin/jdruby; cp -r lib st/lib/jdruby/jdruby; ln -s ~/jdruby/stdlib-4.0 st/lib/jdruby/4.0
  python3 tools/rubyspec.py --impl "$F/st/bin/jdruby -O0" -j8 --timeout 180 --out spec.json $S > spec.log 2>&1
  echo "spec $(grep -a TOTAL spec.log)"
fi
echo GATE_DONE $TAG
