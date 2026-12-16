#!/usr/bin/env bash
# rt21: interleaved Rails server A/B in the quiet lane (one binary, env variants),
# with the GC heap resident averaged from JDRUBY_GC_MEMLOG lines.
#   bash bench/gc/rt21_ab.sh <bindir> <rounds> "<env A>" "<env B>" ...   ("-" = no extra env)
BD="${1:?bindir}"; R="${2:-3}"; shift 2
D="$(dirname "$0")"
for r in $(seq "$R"); do
  i=0
  for v in "$@"; do
    i=$((i + 1))
    [ "$v" = "-" ] && v=""
    tag="ab$i-r$r"
    # shellcheck disable=SC2086
    out=$(bash "$D/rt21_server.sh" "$tag" "$BD" JDRUBY_GC_MEMLOG=1 $v 2>&1)
    res=$(echo "$out" | grep "^result" | sed 's/.*-> //')
    gcs=$(echo "$out" | grep "gcstat window" | sed 's/.*gc_count/gc_count/; s/, allocated.*//')
    yp=$(echo "$out" | grep "pauses young" | awk '{print $5, $6, $7}')
    po=$(echo "$out" | grep "JDGC old" | sed 's/promoted_garbage_mb=\[[^]]*\]//' | awk '{print $3}')
    M="$HOME/jdruby/rt21-out/$tag/memlog.txt"
    # GC heap resident estimate per collection: blocks - released + large (MB); mean/max after t=25 s
    rs=$(awk '{t=0; b=0; rl=0; l=0; for (k=1;k<=NF;k++) { split($k,a,"="); if (a[1]=="t") t=a[2]+0; if (a[1]=="blocks_mb") b=a[2]; if (a[1]=="released_mb") rl=a[2]; if (a[1]=="large_mb") l=a[2]; if (a[1]=="used_mb") u=a[2] } if (t > 25000) { x=b-rl+l; s+=x; n++; if (x>m) m=x; su+=u+l } } END { if (n) printf "gc_res_mean=%.1f gc_res_max=%.1f old_used_mean=%.1f n=%d", s/n, m, su/n, n }' "$M")
    echo "r$r v$i [${v:-default}] $res | $gcs | young p50/p99 $yp | $po | $rs"
  done
done
