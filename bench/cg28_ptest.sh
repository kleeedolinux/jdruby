#!/usr/bin/env bash
# cg28: perf profile of `rails test` (or boot) on the lane, whole process tree.
#   bash bench/cg28_ptest.sh <tag> <jdruby binary> test|boot [VAR=val ...]
TAG="${1:?tag}"; BIN="${2:?bin}"; MODE="${3:?mode}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/perf1/bench/rails; mkdir -p "$R"; cp "$SLOT"/bench/rails/* "$R/"
OUT=~/cg28b/prof/$TAG; rm -rf "$OUT"; mkdir -p "$OUT" ~/cg28b/tbin; P="$OUT/perf.data"
cmp -s "$BIN" ~/cg28b/tbin/jdruby || cp "$BIN" ~/cg28b/tbin/jdruby
APP=~/cg28b/app-t; [ -d "$APP" ] || { cp -r ~/perf1/apps/jd "$APP"; rm -f "$APP"/app/tmp/pids/*.pid; }
sudo sysctl -q kernel.perf_event_paranoid=-1
cd ~/perf1
A=(test); [ "$MODE" = boot ] && A=(boot 1)
bash "$SLOT/tools/quiet.sh" env W="$APP" JD="$HOME/cg28b/tbin/jdruby" JDRUBY_PERFMAP=1 JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0" OUT="$OUT" "$@" \
  PERF="$P" PERF_OPTS="-F 4999 --call-graph fp" timeout 300 bash "$R/run.sh" jd "${A[@]}" 2>&1 | grep -E "^result"
sudo perf report -f -i "$P" --no-children --sort comm,dso,sym --stdio -g none --percent-limit 0 -t '|' 2>/dev/null | grep -v "^#" | grep -v "^$" > "$OUT/all.txt"
sudo perf script -f -i "$P" -F comm,tid,ip,sym,dso 2>/dev/null > "$OUT/script.txt"
echo "== by comm"; sudo perf report -f -i "$P" --no-children --sort comm --stdio -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -12
sudo chown "$(id -u)" "$P"
