#!/usr/bin/env bash
# compat9: every final run on ONE frozen dir (tools/compat9_freeze.sh N), as compat8_final.sh:
# gate, crash campaign app_flow, ruby/spec main + widened, Rails components + PG, rspec, puma,
# nio4r, gem ladder, bootstraptest test_ractor (when its path is given). Every fork/pipe suite
# records the pipe size a fresh pipe gets (F_GETPIPE_SZ) next to its result.
# Logs ~/compat9w/logs/final-<N>/.   nohup bash tools/compat9_final.sh <N> [test_ractor.rb] > /dev/null 2>&1 &
# ONLY=<list> runs a subset: gate campaign btest spec rails gems (default all).
N=$1; BT=${2:-}; ONLY=${ONLY:-gate campaign btest spec rails gems}
F=~/compat9w/bin$N
L=~/compat9w/logs/final-$N; mkdir -p $L
T=$F/tools
has() { case " $ONLY " in *" $1 "*) return 0;; esac; return 1; }
pipesz() { echo "pipe_size=$($HOME/jdruby/ref/bin/ruby -e 'r,w=IO.pipe; print r.fcntl(1032)') $(date +%T)"; }
export JDHOME=$HOME/compat9w/gems GEMLOG=$L/gems
mkdir -p ~/compat9w/gems
[ -d ~/compat9w/gems/gems ] || cp -a ~/compat8w/gems/. ~/compat9w/gems/
for s in home puma rspecmono rspec ladder gem; do
  sed -e 's#compat6w/logs#compat9w/logs/final-'"$N"'#g' -e 's#H=~/compat6w/gems#H=~/compat9w/gems#' -e 's#mkdir -p ~/compat6w$#mkdir -p ~/compat9w#' -e 's#compat6_gem.sh#c9f_gem.sh#g' $T/compat6_$s.sh > $T/c9f_$s.sh
done
{
  echo "binary: $(md5sum $F/jdruby)"
  has gate && { (cd $F && bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1; echo "gate done $(date)"; }
  has campaign && { (cd $F && OUT=$HOME/compat9w/campF$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow ${CAMP:-100} 5) > $L/campaign.log 2>&1; echo "campaign done $(date)"; }
  if has btest && [ -n "$BT" ]; then
    ~/jdruby/ref/bin/ruby $T/compat7_btest.rb ~/jdruby/ref/bin/ruby "$BT" > $L/btest_cruby.txt 2>&1
    JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 ~/jdruby/ref/bin/ruby $T/compat7_btest.rb $F/jdruby "$BT" > $L/btest_jd.txt 2>&1
    echo "btest done $(date)"
  fi
} > $L/progress.txt 2>&1 &
has spec && (bash $T/compat6_spec.sh $F c9f$N > $L/spec.log 2>&1; echo "spec done $(date)" >> $L/progress2.txt) &
has rails && (
  JD=$F/jdruby TMO=400 bash $T/gem_rails_all.sh c9f$N activesupport activemodel activejob actionview actionpack actionmailer actioncable activerecord railties activestorage actiontext actionmailbox > $L/rails_launch.txt 2>&1
  for i in $(seq 1 1440); do grep -q "^ALL DONE\|^done" ~/jdruby/rails-suite-c9f$N/totals.txt 2>/dev/null && break; sleep 30; done
  (cd $F && bash tools/compat5_rails_cruby.sh c9f$N) > $L/rails_cruby.txt 2>&1
  bash $T/compat8_rails_pg.sh $F c9f$N > $L/rails_pg.log 2>&1
  echo "rails done $(date)" >> $L/progress3.txt
) &
has gems && (
  bash $T/c9f_home.sh $F nio4r puma > $L/home.txt 2>&1
  for i in 1 2 3; do B=$F/jdruby LIB=$F/lib TL=6 bash $T/c9f_rspec.sh nio4r spec 2>&1 | grep -E "^==|examples"; done > $L/nio4r.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib TMO=600 bash $T/c9f_puma.sh; pipesz; } > $L/puma.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib bash $T/c9f_rspecmono.sh; pipesz; } > $L/rspec.txt 2>&1
  cd $F && {
    SEED=7 TMO=1500 CRX="-I$HOME/cmp1/gems/gems/nokogiri-1.19.7-x86_64-linux-gnu/lib" bash $T/c9f_ladder.sh $F/jdruby nokogiri
    SEED=7 TMO=1500 bash $T/c9f_ladder.sh $F/jdruby sqlite3 oj msgpack bcrypt dry-types rake minitest
  } > $L/ladder.txt 2>&1
  echo "gems done $(date)" >> $L/progress4.txt
) &
wait
echo FINAL_DONE > $L/done
