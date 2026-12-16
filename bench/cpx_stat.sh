#!/usr/bin/env bash
# cpx: hardware counters of the Rails server process over the measured window
# (quiet lane), per request.
#   bash bench/cpx_stat.sh <tag> jd|yjit|cruby <jdruby binary or -> [VAR=val ...]
# Prints the result line, then counters per request and IPC.
TAG="${1:?tag}"; IMPL="${2:?impl}"; BIN="${3:?bin}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/perf1/bench/rails; mkdir -p "$R"; cp "$SLOT"/bench/rails/* "$R/"
EV="${CPX_EV:-cycles:u,instructions:u,cycles:k,instructions:k,iTLB-load-misses,L1-icache-load-misses,branch-misses,branches,dTLB-load-misses,L1-dcache-load-misses,LLC-load-misses,task-clock}"
sed -e "s/perf record \\\$PO -p \\\$SP -o \"\\\$PERF\"/perf stat -x, -e $EV -p \$SP -o \"\$PERF\"/" "$R/run.sh" > "$R/cpx_stat_run.sh"
grep -q "perf stat -x," "$R/cpx_stat_run.sh" || { echo "sed did not patch run.sh"; exit 2; }
OUT=~/cpxw/stat/$TAG; rm -rf "$OUT"; mkdir -p "$OUT"; P="$OUT/stat.csv"
case "$IMPL" in
  jd) APP=~/cpxw/app-jd; rm -rf "$APP"; cp -r ~/perf1/apps/jd "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      mkdir -p ~/cpxw/sbin; cp "$BIN" ~/cpxw/sbin/jdruby
      E=(W="$APP" JD="$HOME/cpxw/sbin/jdruby" JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"); I=jd ;;
  yjit) APP=~/cpxw/app-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP" YJIT=1); I=cruby ;;
  cruby) APP=~/cpxw/app-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP"); I=cruby ;;
esac
cd ~/perf1
RES=$(bash "$SLOT/tools/quiet.sh" env "${E[@]}" "$@" PORT=$((27100 + RANDOM % 300)) OUT="$OUT" \
  PERF="$P" timeout 400 bash "$R/cpx_stat_run.sh" $I server "${CPX_SECS:-20}" "${CPX_WARM:-20}" 2>&1 | grep -E "^result|gcstat")
echo "$RES"
N=$(echo "$RES" | sed -nE 's/.*GET ([0-9]+) POST ([0-9]+).*/\1 \2/p' | awk '{print $1 + $2}')
sudo chown "$(id -u)" "$P" 2>/dev/null
python3 "$SLOT/bench/cpx_stat.py" "$P" "${N:-0}"
