#!/usr/bin/env bash
# gcx3: Rails server run (quiet lane) with the GC memory log summarised:
# means over the second half of the run (the load phase) of every memlog
# field, per collection kind, plus req/s, peak RSS, GC time, pauses.
#   bash bench/gc/gcx3_mem.sh <tag> <bindir-with-jdruby> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
o="$(bash "$D/rt24_server.sh" "gcx3-$TAG" "$BD" JDRUBY_GC_MEMLOG=1 "$@" 2>&1)"
echo "$o" | grep -E "^result|gcstat|JDGC pauses|JDGC phases|JDGC census|JDGC old|JDGC wall|^JDMEM|rc=|verify|panicked|SEGV" | cut -c1-700
M="$HOME/jdruby/rt24-out/gcx3-$TAG/memlog.txt"
awk -v half="$(( $(wc -l < "$M") / 2 ))" '
NR > half {
  kind = $4; n[kind]++
  for (i = 5; i <= NF; i++) { split($i, kv, "="); if (kv[2] ~ /^[0-9.]+$/) { s[kind, kv[1]] += kv[2]; if (kv[2] + 0 > mx[kind, kv[1]] + 0) mx[kind, kv[1]] = kv[2]; keys[kv[1]] = 1 } }
}
END {
  for (k in n) {
    printf "memlog %s n=%d:", k, n[k]
    split("blocks_mb free_mb released_mb young_blocks_mb used_mb large_mb young_large_mb live_mb young_limit_kb garbage_mb goal_mb", ord, " ")
    for (j = 1; j <= 11; j++) if ((k, ord[j]) in s) printf " %s=%.1f(max %s)", ord[j], s[k, ord[j]] / n[k], mx[k, ord[j]]
    printf "\n"
  }
}' "$M"
