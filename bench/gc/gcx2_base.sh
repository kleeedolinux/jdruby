#!/usr/bin/env bash
# gcx2: baseline of one frozen binary dir: JDGC stats run, perf run, and the
# CRuby / CRuby+YJIT GC.stat windows on the same Rails load (quiet lane).
#   bash bench/gc/gcx2_base.sh <tag> <bindir-with-jdruby> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
echo "=== jd stats ($TAG $*)"
bash "$D/rt24_server.sh" "gcx2-$TAG" "$BD" "$@" 2>&1 | cut -c1-900
if [ -z "${GCX2_NOPERF:-}" ]; then
  echo "=== jd perf"
  RT24_G="${GCX2_G:-}" RT24_ANN="${GCX2_ANN:-}" RT24_CALLERS="${GCX2_CALLERS:-}" bash "$D/rt24_perf.sh" "gcx2-$TAG" "$BD" "$@" 2>&1 | cut -c1-220
fi
if [ -n "${GCX2_RIVALS:-}" ]; then
  cd "$HOME/perf1" || exit 1
  for y in 0 1; do
    echo "=== cruby yjit=$y"
    bash "$D/../../tools/quiet.sh" env YJIT=$y PORT=$((24000 + RANDOM % 1000)) bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -E "^result|gcstat" | cut -c1-400
  done
fi
