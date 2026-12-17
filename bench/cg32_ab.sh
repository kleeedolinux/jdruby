#!/usr/bin/env bash
# cg31 (copy of cg30_ab.sh): server memory runs (MEM_STATS) for each binary, sequential, under quiet.sh.
#   bash bench/cg30_ab.sh <outprefix> <rounds> <bin[,VAR=val...]>... (run from a frozen tree)
P="$1"; R="$2"; shift 2
cd "$(dirname "$0")/.." || exit 1
for r in $(seq 1 "$R"); do
  i=0
  for spec in "$@"; do
    i=$((i + 1))
    IFS=, read -r -a parts <<< "$spec"
    b="${parts[0]}"
    bash tools/quiet.sh bash bench/cg32_cs.sh "$b" "${P}_r${r}_$i" 20 20 JDRUBY_MEM_STATS=1 JDRUBY_MI_STATS=1 "${parts[@]:1}" > "${P}_r${r}_$i.txt" 2>&1
  done
done
echo done > "${P}.done"
