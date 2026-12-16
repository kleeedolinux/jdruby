#!/usr/bin/env bash
# gcx2: interleaved Rails server A/B of env variants on one binary dir.
#   bash bench/gc/gcx2_ab.sh <bindir> <rounds> "<name>:<VAR=val VAR=val>" ...
# ("name:" alone = defaults). One line per run: req/s, GC.stat gc_time,
# lazy sweep / stacks / mark phase ms per run, slow paths, peak RSS.
BD="${1:?bindir}"; N="${2:?rounds}"; shift 2
D="$(cd "$(dirname "$0")" && pwd)"
for r in $(seq 1 "$N"); do
  for v in "$@"; do
    name="${v%%:*}"; envs="${v#*:}"
    # shellcheck disable=SC2086
    o="$(bash "$D/rt24_server.sh" "gcx2ab-$name" "$BD" $envs 2>&1)"
    rs="$(echo "$o" | grep -oE -- '-> [0-9.]+ req/s' | grep -oE '[0-9.]+')"
    pk="$(echo "$o" | grep -oE 'peak [0-9]+ MB' | grep -oE '[0-9]+')"
    gt="$(echo "$o" | grep -oE 'gc_time [0-9]+ ms' | grep -oE '[0-9]+')"
    gc="$(echo "$o" | grep -oE 'gc_count [0-9]+' | grep -oE '[0-9]+')"
    ph="$(echo "$o" | grep -oE 'stacks=[0-9.]+ mark=[0-9.]+|lazy_sweep=[0-9.]+' | tr '\n' ' ')"
    p99="$(echo "$o" | grep 'JDGC pauses cpu' | grep -oE 'p99=[0-9.]+ms p999=[0-9.]+ms')"
    cn="$(grep -hoE 'bg_swept=[0-9]+ bg_fin_skips=[0-9]+ slow_locked=[0-9]+ dense_acq=[0-9]+ ysweep_fast=[0-9]+ ysweep_full=[0-9]+ ysweep_redo=[0-9]+|finalized=[0-9]+' "$HOME/jdruby/rt24-out/gcx2ab-$name/server.log" | tr '\n' ' ')"
    hp="$(echo "$o" | grep -oE 'heap_mb=[0-9.]+|blocks free=[0-9]+ partial=[0-9]+ full=[0-9]+' | tr '\n' ' ')"
    bad="$(echo "$o" | grep -cE 'JDGC ysweep check|JDGC verify|panicked|SEGV|Segmentation|rc=[1-9]')"
    echo "r$r $name req/s=$rs gc_time=$gt gcs=$gc $ph $p99 peak=$pk $cn $hp bad=$bad"
  done
done
