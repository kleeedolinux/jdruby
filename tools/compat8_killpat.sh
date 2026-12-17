#!/usr/bin/env bash
# compat8: KILL every process whose command line matches $1, except this script's own ancestry.
#   bash tools/compat8_killpat.sh '<regex>'
me=$$; anc=" $me "
p=$me
while [ "$p" -gt 1 ]; do p=$(awk '{print $4}' /proc/$p/stat 2>/dev/null || echo 1); anc="$anc$p "; done
n=0
for x in $(pgrep -f "$1"); do
  case "$anc" in *" $x "*) continue;; esac
  kill -9 "$x" 2>/dev/null && n=$((n+1))
done
echo "killed $n"
