#!/usr/bin/env bash
# yj8 final measurements for one binary (box, from slot ~/jdruby/yj8):
#   bash bench/yj8_final.sh BIN
# 1) bench.py micro + kernels on the quiet lane (5 runs) vs CRuby/YJIT, 2) Rails
# scoreboard 3 interleaved rounds, 3) fixed-count allocation tables b0 vs BIN.
B=${1:?bin}
cd ~/jdruby/yj8 || exit 1
mkdir -p ~/yj8w/final
cp "$B" ~/yj8w/final/jdruby
echo "== bench.py micro"
bash tools/quiet.sh python3 tools/bench.py --impl b0=$HOME/yj8w/b0 --impl jd=$HOME/yj8w/final/jdruby --runs 5 --timeout 120 --filter micro 2>&1 | tail -25
echo "== bench.py kernels"
bash tools/quiet.sh python3 tools/bench.py --impl jd=$HOME/yj8w/final/jdruby --runs 5 --timeout 120 --filter kernels 2>&1 | tail -25
echo "== scoreboard"
bash bench/yj8_scoreboard.sh ~/yj8w/final/jdruby ~/jdruby/yj8/lib 3 2>&1 | tail -12
echo "== alloc (fixed count)"
export YJ8_N=1
for b in ~/yj8w/b0 ~/yj8w/final/jdruby; do echo "$b $(NOCR=1 bash bench/yj8_cmp_alloc.sh $b 10 | cut -c1-260)"; done
for b in ~/yj8w/b0 ~/yj8w/final/jdruby; do
  KINDS=1 bash bench/yj8_alloc.sh $b - > /dev/null 2>&1
  echo "kinds $b"; grep -a -A22 "JDGC alloc by kind" ~/yj8w/alloc/server.log | head -23
done
echo FINAL_DONE
