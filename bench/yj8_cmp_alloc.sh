#!/usr/bin/env bash
# yj8: objects/request (GC.stat window) for jdruby vs CRuby vs YJIT, same mix.
#   bash bench/yj8_cmp_alloc.sh BIN [secs]   (not a timing measurement)
SLOT=~/jdruby/yj8
export YJ8_N=${YJ8_N:-1}  # fixed request count (~/yj8w/apps/*/logs/load.rb: 10 x secs iterations per client thread)
B=$1; S=${2:-10}
mkdir -p ~/yj8w/bin3
for i in jd cruby; do
  [ -d ~/yj8w/apps/$i/app ] || { mkdir -p ~/yj8w/apps/$i && cp -a ~/perf1/apps/$i/app ~/perf1/apps/$i/logs ~/yj8w/apps/$i/ && cp -a ~/perf1/apps/$i/db0 ~/yj8w/apps/$i/ 2>/dev/null; }
done
cp "$B" ~/yj8w/bin3/jdruby
R=$SLOT/bench/rails/run.sh
P() { echo $((9300 + RANDOM % 200)); }
echo "jd:    $(timeout 900 env W=$HOME/yj8w/apps/jd JD=$HOME/yj8w/bin3/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$(P) OUT=$HOME/yj8w/cmp bash $R jd server $S $S 2>&1 | grep -a 'gcstat\|^result' | tr '\n' ' ')"
[ -n "${NOCR:-}" ] && exit 0
echo "cruby: $(timeout 900 env W=$HOME/yj8w/apps/cruby PORT=$(P) OUT=$HOME/yj8w/cmpc bash $R cruby server $S $S 2>&1 | grep -a 'gcstat\|^result' | tr '\n' ' ')"
echo "yjit:  $(timeout 900 env W=$HOME/yj8w/apps/cruby YJIT=1 PORT=$(P) OUT=$HOME/yj8w/cmpy bash $R cruby server $S $S 2>&1 | grep -a 'gcstat\|^result' | tr '\n' ' ')"
