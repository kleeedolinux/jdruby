#!/usr/bin/env bash
# cpx3: fixed-load instructions per request at several tier-2 call thresholds.
#   bash bench/cpx3_th.sh <binary> <out file> <threshold> [threshold ...]
# env CPX_WARM / CPX_N as cpx3_fixed.sh.
B="${1:?binary}"; OUT="${2:?out}"; shift 2
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
: > "$OUT"
for c in "$@"; do
  r=$(bash "$SLOT/bench/cpx3_fixed.sh" "c3th$c" jd "$B" JDRUBY_JIT_SYNC=1 JDRUBY_JIT_CALLS="$c" 2>&1 | tail -1)
  echo "calls=$c $r" >> "$OUT"
done
echo done >> "$OUT"
