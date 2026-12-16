#!/usr/bin/env bash
# compat6: stop every run of frozen dir $1 (e.g. bin9) and its Rails tag $2 (e.g. c6c).
#   bash tools/compat6_stop.sh bin9 c6c
D=$1; T=$2
for pat in "compat6w/$D" "snap-$T" "rails-suite-$T" "compat6w/rails-pg" "compat6_final_gems" "compat6_rspecmono" "spec-runs/stage-$T"; do
  for p in $(pgrep -f "$pat"); do
    [ "$p" = "$$" ] || kill "$p" 2>/dev/null
  done
done
sleep 2
echo "left: $(pgrep -fc "compat6w/$D")"
