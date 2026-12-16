#!/usr/bin/env bash
# perf1: switch experiments on the Rails app (box). Usage: bash perf1_exp.sh <reps> <cfg...>
# cfg is NAME=ENVSTRING, e.g. "young_us3000=JDRUBY_GC_YOUNG_US=3000"; "cruby=" / "yjit=" run CRuby.
cd ~/perf1
REPS="$1"; shift
for r in $(seq 1 "$REPS"); do
  for c in "$@"; do
    n="${c%%=*}"; e="${c#*=}"
    impl=jd; extra=
    [ "$n" = cruby ] && impl=cruby
    [ "$n" = yjit ] && { impl=cruby; extra="YJIT=1"; }
    for m in boot test; do
      echo "$n r$r $(env $e $extra OUT=~/perf1/runs/exp_$n timeout 300 bash bench/rails/run.sh $impl $m | grep ^result)"
    done
    echo "$n r$r $(env $e $extra OUT=~/perf1/runs/exp_$n timeout 300 bash bench/rails/run.sh $impl server 20 20 | tr '\n' ' ')"
  done
done
echo EXP_DONE
