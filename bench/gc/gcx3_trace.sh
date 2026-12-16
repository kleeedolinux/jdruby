#!/usr/bin/env bash
# gcx3: per-pause anatomy of young collections on the Rails server (off the
# lane unless LANE=1): every pause is traced (JDRUBY_GC_TRACE_US=1) and the
# trace lines are summed per pause class.
#   bash bench/gc/gcx3_trace.sh <tag> <bindir> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
[ -n "${LANE:-}" ] || export RT23_NOQ=1
bash "$D/rt24_server.sh" "gcx3-$TAG" "$BD" JDRUBY_GC_TRACE_US=1 "$@" 2>&1 | grep -E "^result|gcstat|JDGC phases|JDGC pauses (young|cpu)|JDGC stacks" | cut -c1-300
L="$HOME/jdruby/rt24-out/gcx3-$TAG/server.log"
grep "^JDGC trace young " "$L" | awk '
{
  ms = $4; sub("ms", "", ms)
  cls = "slice"
  for (i = 5; i <= NF; i++) {
    split($i, kv, "="); k = kv[1]; x = kv[2]
    if (k == "weak") cls = "final"
    f[k] = x
  }
  if (cls != "final" && ("stacks" in f) && f["stacks"] + 0 > 0) cls = "rootscan"
  n[cls]++; tot[cls] += ms
  split("remset roots stacks mark weak sweep misc stop other words_ms frames_ms stack_words range_words pinned", ord, " ")
  for (j = 1; j <= 14; j++) if (ord[j] in f) s[cls, ord[j]] += f[ord[j]]
  split($0, rr, "ranges="); if (length(rr) > 1) { split(rr[2], r2, " "); split(r2[1], r3, "/"); rs[cls] += r3[2]; rv[cls] += r3[1] }
  delete f
}
END {
  for (c in n) {
    printf "%-9s n=%d total=%.1fms mean=%.3fms |", c, n[c], tot[c], tot[c] / n[c]
    split("remset roots stacks mark weak sweep misc stop other words_ms frames_ms", ord, " ")
    for (j = 1; j <= 11; j++) printf " %s=%.1f", ord[j], s[c, ord[j]]
    printf " | words/pause=%d range_words/pause=%d ranges visited/scanned per pause=%.1f/%.1f pinned/pause=%d\n", s[c, "stack_words"] / n[c], s[c, "range_words"] / n[c], rv[c] / n[c], rs[c] / n[c], s[c, "pinned"] / n[c]
  }
}'
echo "young collections: $(grep -c "young sweep-setup" "$L")  term attempts: $(grep -c "young term attempt" "$L")"
grep "young sweep-setup" "$L" | awk '{ ms = $5; sub("ms", "", ms); t += ms; split($9, a, "="); ag += a[2]; n++ } END { if (n) printf "sweep-setup mean=%.3fms aging mean=%d\n", t / n, ag / n }'
