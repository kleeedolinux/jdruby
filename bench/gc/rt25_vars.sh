#!/usr/bin/env bash
# rt25: interleaved attribution runs of env variants of one binary.
#   bash bench/gc/rt25_vars.sh <bindir> <rounds> "<VAR=v VAR2=v>" "<...>" ...
# A variant "-" = defaults. Prints result + attr peak/idle per run.
BD="${1:?bindir}"; R="${2:?rounds}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
for r in $(seq 1 "$R"); do
  i=0
  for v in "$@"; do
    i=$((i + 1)); vv="$v"; [ "$v" = - ] && vv=""
    echo "== round $r variant $i: $v"
    # shellcheck disable=SC2086
    bash "$D/rt25_server.sh" "v$$-$i" jd "$BD" $vv 2>&1 | grep -E "^result|^attr (warm|peak|idle|gc)|JDGC wall|JDGC phases" | cut -c1-330
  done
done
