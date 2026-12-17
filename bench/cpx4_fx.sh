#!/usr/bin/env bash
# cpx4 (copy of cpx4_fx.sh): fixed-load instructions per Rails request, new vs old (kill switches), interleaved.
#   bash bench/cpx4_fx.sh <binary> <rounds> <out file> "<old env>" ["<new env>"]
# Emit-time switches must not meet JIT objects compiled under the other setting, so
# each side has its own cache dir (XDG_CACHE_HOME), warmed by one unmeasured run.
# Run from a frozen copy of the slot.
B="${1:?binary}"; N="${2:-2}"; OUT="${3:?out}"; OLD="${4:-}"; NEW="${5:-}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$(basename "$OUT" .txt)"
CN="$HOME/cpx4w/cache-$T-new"; CO="$HOME/cpx4w/cache-$T-old"
rm -rf "$CN" "$CO"; mkdir -p "$CN" "$CO"
: > "$OUT"
run() { bash "$SLOT/bench/cpx4_fixed.sh" "$1" jd "$B" JDRUBY_JIT_SYNC=1 XDG_CACHE_HOME="$2" $3 2>&1 | grep -E "^fx|FAILED|did not"; }
run "${T}wn" "$CN" "$NEW" | sed "s/^/warm-new /" >> "$OUT"
run "${T}wo" "$CO" "$OLD" | sed "s/^/warm-old /" >> "$OUT"
for r in $(seq 1 "$N"); do
  run "${T}n$r" "$CN" "$NEW" | sed "s/^/new /" >> "$OUT"
  run "${T}o$r" "$CO" "$OLD" | sed "s/^/old /" >> "$OUT"
done
rm -rf "$CN" "$CO"
echo done >> "$OUT"
