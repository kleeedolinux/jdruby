#!/usr/bin/env bash
# rt24: Rails server soak (correctness, not a timing measurement: no lane):
# <secs> s of load after 10 s warm-up, the verifier on full cycles and on
# every <every>-th young collection.
#   bash bench/gc/rt24_soak.sh <tag> <bindir> <secs> <every> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; S="${3:-600}"; E="${4:-50}"; shift 4
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt24-app-$TAG"
rm -rf "$APP"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
OUT="$HOME/jdruby/rt24-out/$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
env "$@" JDRUBY_GC_VERIFY=1 JDRUBY_GC_VERIFY_EVERY="$E" W="$APP" JD="$BD/jdruby" PORT=$((24300 + RANDOM % 100)) \
  JDRUBY_GC_STATS=1 OUT="$OUT" timeout $((S + 300)) bash "$H" jd server "$S" 10 2>&1 | grep -E "^result|gcstat"
echo "rc=${PIPESTATUS[0]}"
L="$OUT/server.log"
grep -hE "JDGC verify|JDGC: |panicked|SEGV|Segmentation|fatal" "$L" | head -20
grep -hE "JDGC concurrent|JDGC pauses (young|mark|term|clear)" "$L" | cut -c1-300
echo "verified: $(grep -c . /dev/null) see census; bad lines: $(grep -cE 'JDGC verify|panicked|SEGV|fatal' "$L")"
rm -rf "$APP"
