#!/usr/bin/env bash
# compat11: every final run on ONE frozen dir (tools/compat11_freeze.sh N), as compat10_final.sh:
# gate (conform 0/1/2 + GC stress tiers 1/2, stdlib, native, capi, gem_rails_app cold/warm),
# crash campaign app_flow, ruby/spec main + widened, bootstraptest test_ractor, the redis
# smoke against a real redis-server (tools/compat11_redis_smoke.sh; pipe size recorded).
# Logs ~/compat11w/logs/final-<N>/.   nohup bash tools/compat11_final.sh <N> > /dev/null 2>&1 &
# ONLY=<list> runs a subset: gate campaign btest spec redis (default all).
N=$1; ONLY=${ONLY:-gate campaign btest spec redis}
BT=${BT:-$HOME/jdruby/ref/src/ruby-4.0.9/bootstraptest/test_ractor.rb}
F=~/compat11w/bin$N
L=~/compat11w/logs/final-$N; mkdir -p $L
T=$F/tools
has() { case " $ONLY " in *" $1 "*) return 0;; esac; return 1; }
{
  echo "binary: $(md5sum $F/jdruby)"
  if has gate; then
    (cd $F && PORT=28710 bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1
    for t in 1 2; do echo "gc_stress tier $t: $(cd $F && JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_GC_STRESS=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $F/jdruby --baseline tests/baseline.json --quiet --timeout 180 | grep -a TOTAL)"; done >> $L/gate.log 2>&1
    (cd $F && JD=$F/jdruby W=$F/rapp PORT=28711 bash tools/gem_rails_app.sh > $F/rails_app_warm.log 2>&1; echo "rails_app warm: $(grep -a 'fails:' $F/rails_app_warm.log | tail -1)") >> $L/gate.log 2>&1
    echo "gate done $(date)"
  fi
  has campaign && { (cd $F && OUT=$HOME/compat11w/campF$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow ${CAMP:-100} 5) > $L/campaign.log 2>&1; echo "campaign done $(date)"; }
  if has btest; then
    ~/jdruby/ref/bin/ruby $T/compat7_btest.rb ~/jdruby/ref/bin/ruby "$BT" > $L/btest_cruby.txt 2>&1
    JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 ~/jdruby/ref/bin/ruby $T/compat7_btest.rb $F/jdruby "$BT" > $L/btest_jd.txt 2>&1
    echo "btest done $(date)"
  fi
  has redis && { bash $T/compat11_redis_smoke.sh $F/jdruby > $L/redis.txt 2>&1; echo "redis done $(date)"; }
} > $L/progress.txt 2>&1 &
has spec && (bash $T/compat6_spec.sh $F c11f$N > $L/spec.log 2>&1; echo "spec done $(date)" >> $L/progress2.txt) &
wait
echo FINAL_DONE > $L/done
