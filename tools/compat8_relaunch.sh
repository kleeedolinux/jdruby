#!/usr/bin/env bash
# compat8: stop the c1 run of frozen bin$1, refresh its crash_campaign.sh from the slot, relaunch.
#   bash tools/compat8_relaunch.sh <N> <runs> <parallel>
N=$1
for p in $(pgrep -f "compat8w/bin$N/tools/compat8_c1" ) $(pgrep -f "compat8w/bin$N/tools/crash_campaign"); do kill "$p" 2>/dev/null; done
sleep 3
cp ~/jdruby/compat8/tools/crash_campaign.sh ~/compat8w/bin$N/tools/
t=$(date +%H%M)
[ -d ~/compat8w/camp$N ] && mv ~/compat8w/camp$N ~/compat8w/camp$N-old$t
[ -d ~/compat8w/logs/c1-$N ] && mv ~/compat8w/logs/c1-$N ~/compat8w/logs/c1-$N-old$t
nohup bash ~/compat8w/bin$N/tools/compat8_c1.sh "$N" "${2:-300}" "${3:-6}" > /dev/null 2>&1 &
echo "relaunched bin$N"
