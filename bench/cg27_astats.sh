#!/usr/bin/env bash
# cg27: dispatch counters (JDRUBY_DISPATCH_STATS) for Rails boot vs server.
#   bash bench/cg27_dstats.sh <tag> [warm] [secs]
set -u
TAG=$1; WARM=${2:-10}; SECS=${3:-10}
D=~/cg27prof/as_$TAG; rm -rf "$D"; mkdir -p "$D"
export JD=$HOME/cg27b/jdruby JDRUBY_LIB=$HOME/jdruby/cg27/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_ALLOC_STATS=1 ${CG27_ENV:-}
cd ~/perf1 || exit 1
OUT=$D/srv PORT=$((6400 + RANDOM % 300)) timeout 400 bash bench/rails/run.sh jd server "$WARM" "$SECS" > "$D/run.txt" 2>&1
grep -a '^result' "$D/run.txt"
grep -a -B2 -A80 -i "alloc" "$D/srv/server.log" | head -150
