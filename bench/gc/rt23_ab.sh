#!/usr/bin/env bash
# rt23: interleaved Rails server A/B in the quiet lane (rt21_ab.sh with
# rt23_server.sh and per-binary variants).
#   bash bench/gc/rt23_ab.sh <rounds> "<bindir>|<env>" ...   (env "-" = none)
R="${1:-3}"; shift
D="$(dirname "$0")"
for r in $(seq "$R"); do
  i=0
  for spec in "$@"; do
    i=$((i + 1))
    BD="${spec%%|*}"; v="${spec#*|}"
    [ "$v" = "-" ] && v=""
    tag="${RT23_TAG:-ab}$i-r$r"
    # shellcheck disable=SC2086
    out=$(bash "$D/rt23_server.sh" "$tag" "$BD" JDRUBY_GC_MEMLOG=1 $v 2>&1)
    res=$(echo "$out" | grep "^result" | sed 's/.*-> //')
    gcs=$(echo "$out" | grep "gcstat window" | sed 's/.*gc_count/gc_count/; s/, allocated.*//')
    yp=$(echo "$out" | grep "pauses young" | awk '{print $5, $6, $7}')
    allp=$(echo "$out" | grep "JDGC pauses cpu" | awk '{print $4, $5, $6, $7}')
    po=$(echo "$out" | grep "JDGC old" | sed 's/promoted_garbage_mb=\[[^]]*\]//' | awk '{print $3}')
    cc=$(echo "$out" | grep "JDGC concurrent" | cut -d' ' -f3-8)
    # mutator time in old-cycle pauses: totals of the clear / mark / term / sync pauses
    old=$(echo "$out" | grep -E "JDGC pauses (clear|mark|term|sync) " | awk '{for(k=1;k<=NF;k++){split($k,a,"="); if(a[1]=="total") s=s" "$3":"a[2]; if(a[1]=="n") n=n" "a[2]}} END{print "old_pauses" s}')
    bad=$(echo "$out" | grep -cE "JDGC verify|panicked|SEGV|Segmentation")
    M="$HOME/jdruby/rt23-out/$tag/memlog.txt"
    rs=$(awk '{t=0; b=0; rl=0; l=0; for (k=1;k<=NF;k++) { split($k,a,"="); if (a[1]=="t") t=a[2]+0; if (a[1]=="blocks_mb") b=a[2]; if (a[1]=="released_mb") rl=a[2]; if (a[1]=="large_mb") l=a[2]; if (a[1]=="used_mb") u=a[2] } if (t > 25000) { x=b-rl+l; s+=x; n++; if (x>m) m=x; su+=u+l } } END { if (n) printf "gc_res_mean=%.1f gc_res_max=%.1f old_used_mean=%.1f n=%d", s/n, m, su/n, n }' "$M" 2>/dev/null)
    rss=$(echo "$out" | grep -o "peak_rss[^ ]*" | head -1)
    # full-cycle wall time: memlog full_start -> full_end (after t=25 s)
    cyc=$(grep -v " young " "$M" 2>/dev/null | awk '{for(k=1;k<=NF;k++){split($k,a,"="); if(a[1]=="t") t=a[2]+0} if ($4=="full_start") s=t; else if ($4=="full_end" && s>0 && t>25000) {d=t-s; sum+=d; n++; if(d>mx) mx=d; s=0}} END {if (n) printf "cycle_ms mean=%.0f max=%.0f n=%d", sum/n, mx, n}')
    rs="$rs | $cyc"
    echo "r$r v$i [$BD ${v:-default}] $res | $gcs | young p50/p99 $yp | all-cpu $allp | $po | $rs | $old | $cc | bad=$bad $rss"
  done
done
