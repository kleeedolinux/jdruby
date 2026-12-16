#!/usr/bin/env bash
# compat7: freeze the slot build into ~/compat7w/bin$1 and run, detached, the gate and the
# Rails PG suite (tag c7$1).   bash tools/compat7_launch.sh <N> [gate] [pg]
N=$1; shift
mkdir -p ~/compat7w/logs
[ -d ~/compat7w/gems ] || cp -a ~/compat6w/gems ~/compat7w/gems
bash ~/jdruby/compat7/tools/compat7_freeze.sh "$N"
D=~/compat7w/bin$N
for w in "$@"; do
  case $w in
    gate) (cd "$D" && nohup bash tools/compat6_gate.sh "$D" > "$D/gate.log" 2>&1 &) ;;
    pg) (nohup bash "$D/tools/compat7_rails_pg.sh" "$D" "c7$N" > ~/compat7w/logs/pg$N.log 2>&1 &) ;;
    camp) (cd "$D" && OUT="$D/campaign" JD="$D/jdruby" nohup bash tools/crash_campaign.sh app_flow ${CAMP:-80} 12 > "$D/campaign.log" 2>&1 &) ;;
  esac
done
echo launched
