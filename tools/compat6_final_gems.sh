#!/usr/bin/env bash
# compat6: final gem-suite runs on a frozen dir: rebuild nio4r/puma extensions in the private
# home with its headers, then nio4r x3, puma's test files, the ladder (logs ~/compat6w/logs).
#   bash tools/compat6_final_gems.sh <frozen dir>
F=$1
T=$F/tools
L=~/compat6w/logs
bash $T/compat6_home.sh $F nio4r puma > $L/final_home.txt 2>&1
for i in 1 2 3; do B=$F/jdruby LIB=$F/lib TL=6 bash $T/compat6_rspec.sh nio4r spec 2>&1 | grep -E "^==|examples"; done > $L/nio4r_final.txt 2>&1
B=$F/jdruby LIB=$F/lib TMO=600 bash $T/compat6_puma.sh > $L/puma_final.txt 2>&1
cd $F || exit 1
{
  SEED=7 TMO=1500 CRX="-I$HOME/cmp1/gems/gems/nokogiri-1.19.7-x86_64-linux-gnu/lib" bash $T/compat6_ladder.sh $F/jdruby nokogiri
  SEED=7 TMO=1500 bash $T/compat6_ladder.sh $F/jdruby sqlite3 oj msgpack bcrypt dry-types rake minitest
} > $L/ladder_final.txt 2>&1
echo FINAL_GEMS_DONE >> $L/ladder_final.txt
