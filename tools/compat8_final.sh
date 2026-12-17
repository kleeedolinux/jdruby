#!/usr/bin/env bash
# compat8: every final run on ONE frozen dir (tools/compat8_freeze.sh N): gate, crash campaign
# app_flow 300 (P6, per-cause summary), ruby/spec main + widened, Rails 12 components (sqlite3)
# + activerecord PG with CRuby columns, rspec, puma, nio4r, gem ladder, bootstraptest
# test_ractor (when its path is given). Logs ~/compat8w/logs/final-<N>/.
#   nohup bash tools/compat8_final.sh <N> [test_ractor.rb] > /dev/null 2>&1 &
N=$1; BT=${2:-}
F=~/compat8w/bin$N
L=~/compat8w/logs/final-$N; mkdir -p $L
T=$F/tools
export JDHOME=$HOME/compat8w/gems GEMLOG=$L/gems
for s in home puma rspecmono rspec ladder gem; do
  sed -e 's#compat6w/logs#compat8w/logs/final-'"$N"'#g' -e 's#H=~/compat6w/gems#H=~/compat8w/gems#' -e 's#mkdir -p ~/compat6w$#mkdir -p ~/compat8w#' $T/compat6_$s.sh > $T/c8f_$s.sh
done
sed -i 's#compat6_gem.sh#c8f_gem.sh#g' $T/c8f_ladder.sh
{
  echo "binary: $(md5sum $F/jdruby)"
  (cd $F && bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1
  echo "gate done $(date)"
  (cd $F && OUT=$HOME/compat8w/campF$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow 300 6) > $L/campaign.log 2>&1
  echo "campaign done $(date)"
  if [ -n "$BT" ]; then
    ~/jdruby/ref/bin/ruby $T/compat7_btest.rb ~/jdruby/ref/bin/ruby "$BT" > $L/btest_cruby.txt 2>&1
    JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 ~/jdruby/ref/bin/ruby $T/compat7_btest.rb $F/jdruby "$BT" > $L/btest_jd.txt 2>&1
    echo "btest done $(date)"
  fi
} > $L/progress.txt 2>&1 &
(bash $T/compat6_spec.sh $F c8f$N > $L/spec.log 2>&1; echo "spec done $(date)" >> $L/progress2.txt) &
(
  JD=$F/jdruby TMO=400 bash $T/gem_rails_all.sh c8f$N activesupport activemodel activejob actionview actionpack actionmailer actioncable activerecord railties activestorage actiontext actionmailbox > $L/rails_launch.txt 2>&1
  for i in $(seq 1 1440); do grep -q "^ALL DONE\|^done" ~/jdruby/rails-suite-c8f$N/totals.txt 2>/dev/null && break; sleep 30; done
  (cd $F && bash tools/compat5_rails_cruby.sh c8f$N) > $L/rails_cruby.txt 2>&1
  bash $T/compat8_rails_pg.sh $F c8f$N > $L/rails_pg.log 2>&1
  echo "rails done $(date)" >> $L/progress3.txt
) &
(
  bash $T/c8f_home.sh $F nio4r puma > $L/home.txt 2>&1
  for i in 1 2 3; do B=$F/jdruby LIB=$F/lib TL=6 bash $T/c8f_rspec.sh nio4r spec 2>&1 | grep -E "^==|examples"; done > $L/nio4r.txt 2>&1
  B=$F/jdruby LIB=$F/lib TMO=600 bash $T/c8f_puma.sh > $L/puma.txt 2>&1
  B=$F/jdruby LIB=$F/lib bash $T/c8f_rspecmono.sh > $L/rspec.txt 2>&1
  cd $F && {
    SEED=7 TMO=1500 CRX="-I$HOME/cmp1/gems/gems/nokogiri-1.19.7-x86_64-linux-gnu/lib" bash $T/c8f_ladder.sh $F/jdruby nokogiri
    SEED=7 TMO=1500 bash $T/c8f_ladder.sh $F/jdruby sqlite3 oj msgpack bcrypt dry-types rake minitest
  } > $L/ladder.txt 2>&1
  echo "gems done $(date)" >> $L/progress4.txt
) &
wait
echo FINAL_DONE > $L/done
