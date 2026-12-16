#!/usr/bin/env bash
# rt25: one Rails attribution run through the quiet lane.
#   bash bench/gc/rt25_server.sh <tag> jd <bindir-with-jdruby> [VAR=val ...]
#   bash bench/gc/rt25_server.sh <tag> cruby|yjit
TAG="${1:?tag}"; IMPL="${2:?impl}"; shift 2
BD=""; if [ "$IMPL" = jd ]; then BD="${1:?bindir}"; shift; fi
D="$(cd "$(dirname "$0")" && pwd)"
case "$IMPL" in jd) SRC=jd ;; *) SRC=cruby ;; esac
APP="$HOME/rt25w/app-$TAG"; OUT="$HOME/rt25w/out/$TAG"
rm -rf "$APP" "$OUT"; mkdir -p "$OUT"; cp -r "$HOME/perf1/apps/$SRC" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
export JDRUBY_LIB="$D/../../lib:$HOME/jdruby/stdlib-4.0"
Y=""; [ "$IMPL" = yjit ] && Y="YJIT=1"
I=jd; [ "$IMPL" != jd ] && I=cruby
bash "$D/../../tools/quiet.sh" env "$@" $Y IMPL=$I W="$APP" JD="$BD/jdruby" PORT=$((25000 + RANDOM % 1000)) \
  JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 JDRUBY_GC_MEMSNAP="$OUT/memsnap.req" OUT="$OUT" IDLE="${IDLE:-30}" timeout 400 bash "$D/rt25_run.sh" "${SECS:-20}" "${WARM:-20}" 2>&1 | grep -E "^result|^attr"
grep -hE "JDGC phases|JDGC wall|JDGC pauses|JDGC census|JDGC old|^JDMEM" "$OUT/server.log" | cut -c1-400
rm -rf "$APP"
