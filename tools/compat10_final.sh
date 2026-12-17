#!/usr/bin/env bash
# compat10: every final run on ONE frozen dir (tools/compat10_freeze.sh N), as compat9_final.sh:
# gate (conform 0/1/2 + GC stress, stdlib, native, capi, gem_rails_app cold/warm), crash
# campaign app_flow, ruby/spec main + widened, Rails components + PG, rspec, puma, nio4r, gem
# ladder, sinatra's own test suite, bootstraptest test_ractor (when its path is given). Every
# fork/pipe suite records the pipe size a fresh pipe gets (F_GETPIPE_SZ) next to its result.
# Logs ~/compat10w/logs/final-<N>/.   nohup bash tools/compat10_final.sh <N> [test_ractor.rb] > /dev/null 2>&1 &
# ONLY=<list> runs a subset: gate campaign btest spec rails gems (default all).
N=$1; BT=${2:-}; ONLY=${ONLY:-gate campaign btest spec rails gems}
F=~/compat10w/bin$N
L=~/compat10w/logs/final-$N; mkdir -p $L
T=$F/tools
has() { case " $ONLY " in *" $1 "*) return 0;; esac; return 1; }
pipesz() { echo "pipe_size=$($HOME/jdruby/ref/bin/ruby -e 'r,w=IO.pipe; print r.fcntl(1032)') $(date +%T)"; }
export JDHOME=$HOME/compat9w/gems GEMLOG=$L/gems
# per-run copies of compat6's suite scripts with this run's log/gem dirs (generated into the
# frozen dir, not the tree)
for s in home puma rspecmono rspec ladder gem; do
  sed -e 's#compat6w/logs#compat10w/logs/final-'"$N"'#g' -e 's#H=~/compat6w/gems#H=~/compat9w/gems#' -e 's#mkdir -p ~/compat6w$#mkdir -p ~/compat10w#' -e 's#compat6_gem.sh#c10f_gem.sh#g' $T/compat6_$s.sh > $T/c10f_$s.sh
done
{
  echo "binary: $(md5sum $F/jdruby)"
  if has gate; then
    # compat6_gate (rails_app there is the cold run) + tiers 1/2 under JDRUBY_GC_STRESS=1 +
    # a warm rails_app run in the same app dir (ports 28710/28711)
    (cd $F && PORT=28710 bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1
    for t in 1 2; do echo "gc_stress tier $t: $(cd $F && JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_GC_STRESS=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $F/jdruby --baseline tests/baseline.json --quiet --timeout 180 | grep -a TOTAL)"; done >> $L/gate.log 2>&1
    (cd $F && JD=$F/jdruby W=$F/rapp PORT=28711 bash tools/gem_rails_app.sh > $F/rails_app_warm.log 2>&1; echo "rails_app warm: $(grep -a 'fails:' $F/rails_app_warm.log | tail -1)") >> $L/gate.log 2>&1
    echo "gate done $(date)"
  fi
  has campaign && { (cd $F && OUT=$HOME/compat10w/campF$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow ${CAMP:-100} 5) > $L/campaign.log 2>&1; echo "campaign done $(date)"; }
  if has btest && [ -n "$BT" ]; then
    ~/jdruby/ref/bin/ruby $T/compat7_btest.rb ~/jdruby/ref/bin/ruby "$BT" > $L/btest_cruby.txt 2>&1
    JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 ~/jdruby/ref/bin/ruby $T/compat7_btest.rb $F/jdruby "$BT" > $L/btest_jd.txt 2>&1
    echo "btest done $(date)"
  fi
} > $L/progress.txt 2>&1 &
has spec && (bash $T/compat6_spec.sh $F c10f$N > $L/spec.log 2>&1; echo "spec done $(date)" >> $L/progress2.txt) &
has rails && (
  JD=$F/jdruby TMO=400 bash $T/gem_rails_all.sh c10f$N activesupport activemodel activejob actionview actionpack actionmailer actioncable activerecord railties activestorage actiontext actionmailbox > $L/rails_launch.txt 2>&1
  for i in $(seq 1 1440); do grep -q "^ALL DONE\|^done" ~/jdruby/rails-suite-c10f$N/totals.txt 2>/dev/null && break; sleep 30; done
  (cd $F && bash tools/compat5_rails_cruby.sh c10f$N) > $L/rails_cruby.txt 2>&1
  bash $T/compat8_rails_pg.sh $F c10f$N > $L/rails_pg.log 2>&1
  echo "rails done $(date)" >> $L/progress3.txt
) &
has gems && (
  bash $T/c10f_home.sh $F nio4r puma > $L/home.txt 2>&1
  for i in 1 2 3; do B=$F/jdruby LIB=$F/lib TL=6 bash $T/c10f_rspec.sh nio4r spec 2>&1 | grep -E "^==|examples"; done > $L/nio4r.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib TMO=600 bash $T/c10f_puma.sh; pipesz; } > $L/puma.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib bash $T/c10f_rspecmono.sh; pipesz; } > $L/rspec.txt 2>&1
  cd $F && {
    SEED=7 TMO=1500 CRX="-I$HOME/cmp1/gems/gems/nokogiri-1.19.7-x86_64-linux-gnu/lib" bash $T/c10f_ladder.sh $F/jdruby nokogiri
    SEED=7 TMO=1500 bash $T/c10f_ladder.sh $F/jdruby sqlite3 oj msgpack bcrypt dry-types rake minitest
  } > $L/ladder.txt 2>&1
  # sinatra's own suite (no integration tests: they need sinatra-contrib's runner); the same
  # mustermann 3.1.1 on both sides
  JD=$F/jdruby ROOT_LIB=$F/lib TMO=900 bash $T/compat10_gem_suite.sh sinatra https://github.com/sinatra/sinatra v4.2.2 minitest "test/{[a-h]*,indifferent*,[j-z]*}_test.rb" rack-protection/lib $HOME/cmp1/gems/gems/mustermann-3.1.1/lib > $L/sinatra.txt 2>&1
  echo "gems done $(date)" >> $L/progress4.txt
) &
wait
echo FINAL_DONE > $L/done
