#!/usr/bin/env bash
# compat4: kill every process whose command line contains one of the given patterns
# (never this script itself).
#   bash tools/compat4_kill.sh <pattern>...
me=$$
for pat in "$@"; do
  for p in $(pgrep -f -- "$pat"); do
    [ "$p" = "$me" ] && continue
    [ "$p" = "$PPID" ] && continue
    grep -qa compat4_kill "/proc/$p/cmdline" 2>/dev/null && continue
    kill "$p" 2>/dev/null
  done
done
echo killed
