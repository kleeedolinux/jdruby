#!/usr/bin/env bash
# al3: Step 0 allocation table. JDRuby: two server runs (fixed request count YJ8_N=1,
# S1 and S2 seconds of load after 10 s warm-up) with JDRUBY_ALLOC_STATS; per-request
# numbers = difference / request difference (boot + warm-up cancel). CRuby: one run with
# bench/al3_cruby_alloc.rb (allocation tracing over the measured window).
#   bash bench/al3_alloc.sh BIN TAG [cruby]      env: S1 (0) S2 (20) WU warm-up (20); fixed request count: ~/yj8w apps load.rb, JDENV (extra env)
SLOT=${SLOT:-$HOME/jdruby/al3}
export YJ8_N=1
B=$1; TAG=$2; W0=$HOME/al3w
S1=${S1:-0}; S2=${S2:-20}; WU=${WU:-20}
O=$W0/alloc-$TAG; mkdir -p $O $W0/bin-$TAG
cp "$B" $W0/bin-$TAG/jdruby
rm -rf $W0/rails-$TAG; cp -a $SLOT/bench/rails $W0/rails-$TAG
# the CRuby tracing dump runs at exit for minutes: wait up to 15 min before the kill
sed -i 's/seq 1 300); do kill -0/seq 1 9000); do kill -0/' $W0/rails-$TAG/run.sh
for a in jd-$TAG cruby; do
  [ -d $W0/app-$a/app ] || { mkdir -p $W0/app-$a && cp -a ~/yj8w/apps/${a%%-*}/app ~/yj8w/apps/${a%%-*}/logs ~/yj8w/apps/${a%%-*}/db0 $W0/app-$a/; }
done
cp $SLOT/bench/al3_cruby_alloc.rb $W0/app-cruby/app/config/initializers/zz_al3_alloc.rb
[ -n "${CR_ONLY:-}" ] || for s in $S1 $S2; do
  P=$((28900 + RANDOM % 50))
  r=$(timeout 1500 env W=$W0/app-jd-$TAG ${JDENV:-} JDRUBY_ALLOC_STATS=1 JDRUBY_ALLOC_STATS_TOP=3000 JD=$W0/bin-$TAG/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$O/jd$s bash $W0/rails-$TAG/run.sh jd server $s $WU 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[jd $TAG S=$s] $r"
done
if [ "${3:-}" = cruby ]; then
  P=$((28950 + RANDOM % 40))
  r=$(timeout 1500 env W=$W0/app-cruby AL3_ALLOC=$O/cruby.txt PORT=$P OUT=$O/cr bash $W0/rails-$TAG/run.sh cruby server $S2 $WU 2>&1 | grep -a '^result\|gcstat' | tr '\n' ' ')
  echo "[cruby S=$S2] $r"
fi
python3 $SLOT/bench/al3_table.py $O/jd$S1 $O/jd$S2 $O/cruby.txt $O/cr > $O/table.txt 2>&1
echo "table: $O/table.txt"
