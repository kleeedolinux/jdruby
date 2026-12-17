#!/usr/bin/env bash
# cg30: lane batch for b5: server A/B (hand compaction), boot, rails test jd vs CRuby + perf.
cd "$(dirname "$0")/.." || exit 1
B=$HOME/cg30b/b5/jdruby
bash bench/cg30_ab.sh $HOME/cg30b/ab5 2 $B $B,JDRUBY_HAND_COMPACT=0
bash tools/quiet.sh bash bench/cg30_boot.sh $B $HOME/cg30b/boot5 3 > $HOME/cg30b/boot5.txt 2>&1
W=$HOME/cg30b/railsapp2 bash tools/quiet.sh bash bench/cg30_rtest.sh cruby $HOME/cmp1/ruby/bin/ruby $HOME/cg30b/rt_cr 3 > $HOME/cg30b/rt5.txt 2>&1
W=$HOME/cg30b/railsapp2 PERF=1 bash tools/quiet.sh bash bench/cg30_rtest.sh jd $B $HOME/cg30b/rt_jd 3 >> $HOME/cg30b/rt5.txt 2>&1
echo done > $HOME/cg30b/run5.done
