#!/usr/bin/env bash
# rt24: GC stats of one benchmark run per variant (run under tools/quiet.sh).
#   bash bench/gc/rt24_bt.sh <binary> <script> "VAR=v ..." ...
B="$1"; S="$2"; shift 2
for vars in "$@"; do
  echo "== $vars"
  # shellcheck disable=SC2086
  /usr/bin/time -f "wall=%e s rss=%M KB user=%U sys=%S" env $vars JDRUBY_GC_STATS=1 "$B" "$S" 2>&1 >/dev/null \
    | grep -E "^JDGC: |JDGC concurrent|JDGC pauses (all|mark|young)|JDGC phases|JDGC wall|wall=" | cut -c1-330
done
