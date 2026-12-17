#!/usr/bin/env bash
# cpx4: fixed-load instructions per request, two binaries interleaved (own cache dir each).
#   bash bench/cpx4_bin_ab.sh <new bin> <old bin> <rounds> <out> ["<new env>"] ["<old env>"]
NB="${1:?new}"; OB="${2:?old}"; N="${3:-3}"; OUT="${4:?out}"; NE="${5:-}"; OE="${6:-}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$(basename "$OUT" .txt)"
CN="$HOME/cpx4w/cache-$T-new"; CO="$HOME/cpx4w/cache-$T-old"
rm -rf "$CN" "$CO"; mkdir -p "$CN" "$CO"
: > "$OUT"
run() { bash "$SLOT/bench/cpx4_fixed.sh" "$1" jd "$2" JDRUBY_JIT_SYNC=1 XDG_CACHE_HOME="$3" $4 2>&1 | grep -E "^fx|FAILED|did not"; }
run "${T}wn" "$NB" "$CN" "$NE" | sed "s/^/warm-new /" >> "$OUT"
run "${T}wo" "$OB" "$CO" "$OE" | sed "s/^/warm-old /" >> "$OUT"
for r in $(seq 1 "$N"); do
  run "${T}n$r" "$NB" "$CN" "$NE" | sed "s/^/new /" >> "$OUT"
  run "${T}o$r" "$OB" "$CO" "$OE" | sed "s/^/old /" >> "$OUT"
done
rm -rf "$CN" "$CO"
echo done >> "$OUT"
