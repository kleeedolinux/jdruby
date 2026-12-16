#!/usr/bin/env bash
# rt20: Rails server run with the per-pause breakdown log.
# Usage (box, slot dir): bash bench/gc/rt20_server.sh <tag> [pause_log_us] [extra env...]
# Needs ~/jdruby/rt20-bin/jdruby (copy of the slot build).
TAG="${1:-a}"; US="${2:-1000}"; shift 2 || true
JD="$HOME/jdruby/rt20-bin/jdruby"
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt20-perfapp-jd"
[ -d "$APP" ] || cp -r "$HOME/perf1/apps/jd" "$APP"
OUT="$HOME/jdruby/rt20-out/$TAG"
rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="${RT20_LIB:-$HOME/jdruby/rt20/lib}:$HOME/jdruby/stdlib-4.0"
echo "load: $(cat /proc/loadavg)"
env "$@" W="$APP" JD="$JD" PORT=$((20000 + RANDOM % 9000)) JDRUBY_GC_STATS=1 JDRUBY_GC_PAUSE_LOG_US="$US" OUT="$OUT" \
  timeout 300 bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
L="$OUT/server.log"
grep -h "JDGC stacks\|JDGC pauses\|young_collections\|pause_limit" "$L" | head -8
echo "logged pauses: $(grep -c 'JDGC PAUSE_LIMIT' "$L")"
grep 'JDGC PAUSE_LIMIT' "$L" | sort -t' ' -k4 -g -r 2>/dev/null | awk '{ $1=""; print }' | sort -k3 -r | head -25
