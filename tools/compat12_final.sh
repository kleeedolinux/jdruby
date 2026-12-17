#!/usr/bin/env bash
# compat12: every final run on ONE frozen dir (tools/compat12_freeze.sh N; it has shim/):
# gate (conform 0/1/2 + GC stress tiers 1/2, stdlib, native, capi, gem_rails_app cold/warm),
# crash campaign app_flow, bootstraptest test_ractor, ruby/spec main + widened, Rails 12
# components (sqlite3) + ActiveRecord on PostgreSQL, nio4r, puma, rspec-*, the gem ladder,
# sinatra's suite, the redis smoke (compat11) and the real redis-client / sidekiq suites
# against a user-built redis-server (tools/compat12_redis_suites.sh). Fork/pipe suites record
# the pipe size next to their result.
# Logs ~/compat12w/logs/final-<N>/.   nohup bash tools/compat12_final.sh <N> > /dev/null 2>&1 &
# ONLY=<list> runs a subset: gate campaign btest spec rails gems redis (default all).
# Heavy parts run one after another (spec, then rails), the light ones beside them.
N=$1; ONLY=${ONLY:-gate campaign btest spec rails gems redis}
BT=${BT:-$HOME/jdruby/ref/src/ruby-4.0.9/bootstraptest/test_ractor.rb}
F=~/compat12w/bin$N
L=~/compat12w/logs/final-$N; mkdir -p $L
T=$F/tools
has() { case " $ONLY " in *" $1 "*) return 0;; esac; return 1; }
pipesz() { echo "pipe_size=$($HOME/jdruby/ref/bin/ruby -e 'r,w=IO.pipe; print r.fcntl(1032)') $(date +%T)"; }
export JDHOME=$HOME/compat9w/gems GEMLOG=$L/gems
# per-run copies of compat6's suite scripts with this run's log/gem dirs (written into the
# frozen dir, not the tree)
for s in home puma rspecmono rspec ladder gem; do
  sed -e 's#compat6w/logs#compat12w/logs/final-'"$N"'#g' -e 's#H=~/compat6w/gems#H=~/compat9w/gems#' -e 's#mkdir -p ~/compat6w$#mkdir -p ~/compat12w#' -e 's#compat6_gem.sh#c12f_gem.sh#g' $T/compat6_$s.sh > $T/c12f_$s.sh
done
{
  echo "binary: $(md5sum $F/jdruby)"
  if has gate; then
    (cd $F && PORT=28710 bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1
    for t in 1 2; do echo "gc_stress tier $t: $(cd $F && JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_GC_STRESS=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $F/jdruby --baseline tests/baseline.json --quiet --timeout 180 | grep -a TOTAL)"; done >> $L/gate.log 2>&1
    (cd $F && JD=$F/jdruby W=$F/rapp PORT=28711 bash tools/gem_rails_app.sh > $F/rails_app_warm.log 2>&1; echo "rails_app warm: $(grep -a 'fails:' $F/rails_app_warm.log | tail -1)") >> $L/gate.log 2>&1
    echo "gate done $(date)"
  fi
  has campaign && { (cd $F && OUT=$HOME/compat12w/campF$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow ${CAMP:-100} 5) > $L/campaign.log 2>&1; echo "campaign done $(date)"; }
  if has btest; then
    ~/jdruby/ref/bin/ruby $T/compat7_btest.rb ~/jdruby/ref/bin/ruby "$BT" > $L/btest_cruby.txt 2>&1
    JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 ~/jdruby/ref/bin/ruby $T/compat7_btest.rb $F/jdruby "$BT" > $L/btest_jd.txt 2>&1
    echo "btest done $(date)"
  fi
  if has redis; then
    bash $T/compat11_redis_smoke.sh $F/jdruby > $L/redis.txt 2>&1
    { pipesz; JD=$F/jdruby ROOT_LIB=$F/lib bash $T/compat12_redis_suites.sh; pipesz; } > $L/redis_suites.txt 2>&1
    echo "redis done $(date)"
  fi
} > $L/progress.txt 2>&1 &
(
  has spec && { bash $T/compat6_spec.sh $F c12f$N > $L/spec.log 2>&1; echo "spec done $(date)"; }
  if has rails; then
    JD=$F/jdruby TMO=400 bash $T/gem_rails_all.sh c12f$N activesupport activemodel activejob actionview actionpack actionmailer actioncable activerecord railties activestorage actiontext actionmailbox > $L/rails_launch.txt 2>&1
    for i in $(seq 1 1440); do grep -q "^ALL DONE\|^done" ~/jdruby/rails-suite-c12f$N/totals.txt 2>/dev/null && break; sleep 30; done
    (cd $F && bash tools/compat5_rails_cruby.sh c12f$N) > $L/rails_cruby.txt 2>&1
    bash $T/compat8_rails_pg.sh $F c12f$N > $L/rails_pg.log 2>&1
    echo "rails done $(date)"
  fi
) > $L/progress2.txt 2>&1 &
has gems && (
  bash $T/c12f_home.sh $F nio4r puma > $L/home.txt 2>&1
  for i in 1 2 3; do B=$F/jdruby LIB=$F/lib TL=6 bash $T/c12f_rspec.sh nio4r spec 2>&1 | grep -E "^==|examples"; done > $L/nio4r.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib TMO=600 bash $T/c12f_puma.sh; pipesz; } > $L/puma.txt 2>&1
  { pipesz; B=$F/jdruby LIB=$F/lib bash $T/c12f_rspecmono.sh; pipesz; } > $L/rspec.txt 2>&1
  cd $F && {
    SEED=7 TMO=1500 CRX="-I$HOME/cmp1/gems/gems/nokogiri-1.19.7-x86_64-linux-gnu/lib" bash $T/c12f_ladder.sh $F/jdruby nokogiri
    SEED=7 TMO=1500 bash $T/c12f_ladder.sh $F/jdruby sqlite3 oj msgpack bcrypt dry-types rake minitest
  } > $L/ladder.txt 2>&1
  JD=$F/jdruby ROOT_LIB=$F/lib TMO=900 bash $T/compat10_gem_suite.sh sinatra https://github.com/sinatra/sinatra v4.2.2 minitest "test/{[a-h]*,indifferent*,[j-z]*}_test.rb" rack-protection/lib $HOME/cmp1/gems/gems/mustermann-3.1.1/lib > $L/sinatra.txt 2>&1
  echo "gems done $(date)" >> $L/progress4.txt
) &
wait
echo FINAL_DONE > $L/done
