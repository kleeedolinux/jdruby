#!/bin/bash
# cg22: frozen-literal site cache A/B (JDRUBY_FSTR_CACHE=0 = old path),
# JIT + AOT + YJIT, ROUNDS interleaved rounds of best-of-5.
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
R=~/jdruby/ref/bin/ruby
O=/tmp/cg22_aot; mkdir -p $O
uptime
for s in bench/annot/fstr_plain.rb bench/annot/fstr_frozen.rb bench/micro/string_build.rb; do
  k=$(basename $s .rb)
  JDRUBY_FSTR_CACHE=0 $B build --release $s -o $O/${k}_old >/dev/null 2>&1 || echo "build failed $s"
  $B build --release $s -o $O/${k}_new >/dev/null 2>&1 || echo "build failed $s"
  o1=$($B $s 2>&1 | md5sum); o2=$($R $s 2>&1 | md5sum); o3=$($O/${k}_new 2>&1 | md5sum)
  [ "$o1" = "$o2" ] && [ "$o1" = "$o3" ] || echo "OUTPUT DIFF $s"
done
for r in $(seq ${ROUNDS:-3}); do
  for s in bench/annot/fstr_plain.rb bench/annot/fstr_frozen.rb bench/micro/string_build.rb; do
    k=$(basename $s .rb)
    echo "r$r $k jit old/new [$(JDRUBY_FSTR_CACHE=0 bash tools/cg20_ab.sh $B $s) $(bash tools/cg20_ab.sh $B $s)] aot old/new [$(bash tools/cg20_ab.sh $O/${k}_old) $(bash tools/cg20_ab.sh $O/${k}_new)] yjit [$(bash tools/cg20_ab.sh $R --yjit $s)]"
  done
done
rm -rf $O
uptime
