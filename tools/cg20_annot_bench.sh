#!/bin/bash
# cg20: plain vs annotated (bench/annot) in JIT, `jdruby build --release` AOT
# and CRuby+YJIT with the shim. Best of CG20_RUNS (default 5).
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
R=~/jdruby/ref/bin/ruby
O=/tmp/cg20_aot; mkdir -p $O
uptime
for k in ${CG20_BENCH:-arith sealed point}; do
  for f in plain annot; do
    s=bench/annot/${k}_$f.rb
    [ -f $s ] || continue
    $B build --release $s -o $O/${k}_$f >/dev/null 2>&1 || echo "build failed $s"
    o1=$($B $s 2>&1 | head -c 30); o2=$($R -I shim/jdruby-annotations/lib $s 2>&1 | head -c 30); o3=$($O/${k}_$f 2>&1 | head -c 30)
    [ "$o1" = "$o2" ] && [ "$o1" = "$o3" ] || echo "OUTPUT DIFF $s: jd=$o1 ruby=$o2 aot=$o3"
    echo "$k/$f jit[$(bash tools/cg20_ab.sh $B $s)] aot[$(bash tools/cg20_ab.sh $O/${k}_$f)] yjit[$(bash tools/cg20_ab.sh $R --yjit -I shim/jdruby-annotations/lib $s)]"
  done
done
rm -rf $O
uptime
