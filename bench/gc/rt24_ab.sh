#!/usr/bin/env bash
# rt24: interleaved Rails server A/B on the quiet lane.
#   bash bench/gc/rt24_ab.sh <rounds> "<tag>|<bindir>|VAR=v VAR2=v" ...
# Per run prints req/s, gcstat line, young pauses, JDGC summary, RSS.
R="${1:?rounds}"; shift
D="$(dirname "$0")"
for r in $(seq 1 "$R"); do
  for spec in "$@"; do
    IFS='|' read -r tag bd vars <<< "$spec"
    echo "### round $r $tag"
    # shellcheck disable=SC2086
    bash "$D/rt24_server.sh" "$tag-r$r" "$bd" $vars 2>&1 \
      | grep -E "^result|gcstat|pauses (all|young|cpu)|JDGC phases|JDGC wall|^JDGC: |JDMEM rss|JDMEM gc blocks|panicked|SEGV" | cut -c1-260
  done
done
