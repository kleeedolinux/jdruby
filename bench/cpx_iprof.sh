#!/usr/bin/env bash
# cpx: INSTRUCTION profile of the Rails server over the measured window, per request.
# Samples on instructions:u (period 200003) with frame-pointer call graphs, so the
# attribution does not depend on box load: runs OFF the quiet lane.
#   bash bench/cpx_iprof.sh <tag> jd|yjit|cruby <jdruby binary (frame-pointer build) or -> [VAR=val ...]
# Output dir ~/cpxw/iprof/<tag>: perf.data, script.txt, all.txt (self by sym), n (requests).
TAG="${1:?tag}"; IMPL="${2:?impl}"; BIN="${3:?bin}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/cpxw/rails; mkdir -p "$R"; cp "$SLOT"/bench/rails/* "$R/"
sed -e 's/export RUBYOPT_EXTRA=--yjit/export RUBYOPT_EXTRA="--yjit ${YJIT_EXTRA:-}"/' "$R/run.sh" > "$R/cpx_irun.sh"
OUT=~/cpxw/iprof/$TAG; rm -rf "$OUT"; mkdir -p "$OUT"; P="$OUT/perf.data"
case "$IMPL" in
  jd) APP=~/cpxw/iapp-jd; rm -rf "$APP"; cp -r ~/perf1/apps/jd "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      mkdir -p ~/cpxw/ibin; cp "$BIN" ~/cpxw/ibin/jdruby
      E=(W="$APP" JD="$HOME/cpxw/ibin/jdruby" JDRUBY_PERFMAP=1 JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"); I=jd ;;
  yjit) APP=~/cpxw/iapp-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP" YJIT=1 YJIT_EXTRA=--yjit-perf); I=cruby ;;
  cruby) APP=~/cpxw/iapp-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP"); I=cruby ;;
esac
cd ~/perf1
RES=$(env "${E[@]}" "$@" PORT=$((27400 + RANDOM % 250)) OUT="$OUT" PERF="$P" PERF_OPTS="-e instructions:u -c ${CPX_PERIOD:-200003} ${CPX_G--g}" \
  timeout 600 bash "$R/cpx_irun.sh" $I server "${CPX_SECS:-20}" "${CPX_WARM:-20}" 2>&1 | grep -E "^result|gcstat")
echo "$RES"
N=$(echo "$RES" | sed -nE 's/.*GET ([0-9]+) POST ([0-9]+).*/\1 \2/p' | awk '{print $1 + $2}'); echo "${N:-0}" > "$OUT/n"
sudo chown "$(id -u)" "$P"
perf script -f -i "$P" -F comm,tid,ip,sym,dso 2>/dev/null > "$OUT/script.txt"
perf report -f -i "$P" --no-children --sort comm,dso,sym --stdio -g none --percent-limit 0 -t '|' 2>/dev/null | grep -v "^#" | grep -v "^$" > "$OUT/all.txt"
S=$(grep -c "^[^ 	]" "$OUT/script.txt")
echo "requests $N samples $S -> $(awk -v s="$S" -v n="$N" -v c="${CPX_PERIOD:-200003}" 'BEGIN{printf "%.2f", s * c / n / 1e6}') M user instructions per request (whole process)"
