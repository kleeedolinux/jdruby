#!/usr/bin/env bash
# rt25: interleaved memory/throughput board: JDRuby (binary dir) vs CRuby vs
# CRuby+YJIT, <rounds> rounds through the quiet lane (rt25_server.sh), with
# the attribution lines (boot/warm/peak/idle/gc).
#   bash bench/gc/rt25_board.sh <bindir-with-jdruby> <rounds> [VAR=val ...]
BD="${1:?bindir}"; R="${2:?rounds}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
for r in $(seq 1 "$R"); do
  echo "== round $r jd"; bash "$D/rt25_server.sh" "b$$-jd" jd "$BD" "$@" 2>&1 | grep -E "^result|^attr" | cut -c1-260
  echo "== round $r cruby"; bash "$D/rt25_server.sh" "b$$-c" cruby 2>&1 | grep -E "^result|^attr" | cut -c1-200
  echo "== round $r yjit"; bash "$D/rt25_server.sh" "b$$-y" yjit 2>&1 | grep -E "^result|^attr" | cut -c1-200
done
