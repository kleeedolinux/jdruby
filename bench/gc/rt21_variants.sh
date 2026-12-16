#!/usr/bin/env bash
# rt21: Rails server once per env variant, summary lines only.
#   bash bench/gc/rt21_variants.sh <bindir> "<VAR=val VAR=val>" "<...>" ...
# (each quoted argument is one variant; "-" = no extra env). Set RT21_NOQ=1 to skip the lane.
BD="${1:?bindir}"; shift
D="$(dirname "$0")"
i=0
for v in "$@"; do
  i=$((i + 1))
  [ "$v" = "-" ] && v=""
  echo "=== variant $i: ${v:-default}"
  # shellcheck disable=SC2086
  bash "$D/rt21_server.sh" "var$i" "$BD" $v 2>&1 | grep -E "^result|gcstat|JDMEM rss|JDMEM gc|pauses young|pauses all|JDGC old|census|JDGC: " | cut -c1-400
done
