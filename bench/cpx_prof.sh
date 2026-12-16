#!/usr/bin/env bash
# cpx (from cg28_prof.sh): whole-lane perf profile of one Rails server measured window (jd or yjit).
#   bash bench/cg28_prof.sh <tag> jd|yjit|cruby <jdruby binary or -> [VAR=val ...]
# Records every CPU of the lane (-a -C lane) so the compile server, the load
# client and the kernel are all in the table; report is split by comm/dso/sym.
TAG="${1:?tag}"; IMPL="${2:?impl}"; BIN="${3:?bin}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/perf1/bench/rails; mkdir -p "$R"; cp "$SLOT"/bench/rails/* "$R/"
sed -e 's/perf record \$PO -p \$SP/perf record $PO ${PERF_TGT:--p $SP}/' \
    -e 's/export RUBYOPT_EXTRA=--yjit/export RUBYOPT_EXTRA="--yjit ${YJIT_EXTRA:-}"/' "$R/run.sh" > "$R/cpx_run.sh"
OUT=~/cpxw/prof/$TAG; rm -rf "$OUT"; mkdir -p "$OUT"; P="$OUT/perf.data"
sudo sysctl -q kernel.perf_event_paranoid=-1
case "$IMPL" in
  jd) APP=~/cpxw/app-jd; rm -rf "$APP"; cp -r ~/perf1/apps/jd "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      mkdir -p ~/cpxw/pbin; cp "$BIN" ~/cpxw/pbin/jdruby
      E=(W="$APP" JD="$HOME/cpxw/pbin/jdruby" JDRUBY_PERFMAP=1 JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"); I=jd ;;
  yjit) APP=~/cpxw/app-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP" YJIT=1 YJIT_EXTRA=--yjit-perf); I=cruby ;;
  cruby) APP=~/cpxw/app-cr; rm -rf "$APP"; cp -r ~/perf1/apps/cruby "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
      E=(W="$APP"); I=cruby ;;
esac
cd ~/perf1
bash "$SLOT/tools/quiet.sh" env "${E[@]}" "$@" PORT=$((27400 + RANDOM % 300)) OUT="$OUT" \
  PERF="$P" PERF_OPTS="-F 1999 ${CPX_G:-}" PERF_TGT="-a -C 12-15,28-31" timeout 400 bash "$R/cpx_run.sh" $I server 20 20 2>&1 | grep -E "^result|gcstat"
sudo perf report -i "$P" --no-children --sort comm,dso,sym --stdio -g none -f --percent-limit 0 -t '|' 2>/dev/null \
  | grep -v "^#" | grep -v "^$" > "$OUT/all.txt"
echo "== by comm"; sudo perf report -i "$P" --no-children --sort comm --stdio -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -15
echo "== by comm,dso"; sudo perf report -i "$P" --no-children --sort comm,dso --stdio -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -30
sudo chown "$(id -u)" "$P"
