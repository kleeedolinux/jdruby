#!/usr/bin/env bash
# yj3: request-path profile with JIT names, run inside tools/quiet.sh.
#   bash bench/yj3_prof.sh jd|yjit|cruby <tag> [warm secs] [secs]
# Needs bench/rails in ~/perf1 (run.sh). JD=<binary> for jd.
set -u
IMPL=$1; TAG=$2; WARM=${3:-20}; SECS=${4:-20}
# quiet.sh (systemd-run) drops the environment: binary and lib from ~/yj3
D=~/yj3/prof/$TAG; rm -rf "$D"; mkdir -p "$D/bin"
cp ${JD:-$HOME/yj3/bin/jdruby} "$D/bin/jdruby"   # perf symbolizes from this file later
export JD=$D/bin/jdruby JDRUBY_LIB=${YJ3_LIB:-$HOME/yj3/lib}:$HOME/jdruby/stdlib-4.0
cd ~/perf1
case "$IMPL" in
  jd) export JDRUBY_PERFMAP=1; I=jd ;;
  yjit) export RUBYOPT_EXTRA="--yjit --yjit-perf"; I=cruby ;;
  cruby) I=cruby ;;
esac
W=$HOME/yj3/apps/$I OUT=$D PERF=$D/perf.data PERF_OPTS="--call-graph fp -F 999" PORT=$((5100 + RANDOM % 800)) \
  timeout 400 bash bench/rails/run.sh $I server $WARM $SECS > "$D/run.txt" 2>&1
echo "rc=$?"
cat "$D/run.txt" | grep -a '^result\|gcstat'
