#!/usr/bin/env bash
# gcx3: lane A/B of the footprint changes on one binary dir (interleaved).
#   setsid -f nohup bash bench/gc/gcx3_ab2.sh <bindir> <rounds> <outfile> [wait-file]
# Variants: defaults / fixed aging cap / old free-block retention / both off /
# promotion age 2. Waits for "DONE" in <wait-file> first when given.
BD="${1:?bindir}"; N="${2:-3}"; OUT="${3:?outfile}"; WAIT="${4:-}"
D="$(cd "$(dirname "$0")" && pwd)"
if [ -n "$WAIT" ]; then
  for _ in $(seq 1 720); do grep -q DONE "$WAIT" 2>/dev/null && break; sleep 10; done
fi
bash "$D/gcx2_ab.sh" "$BD" "$N" \
  "def:" \
  "capfix:JDRUBY_GC_AGING_SCALE=0" \
  "retold:JDRUBY_GC_RETAIN_DEMAND=0" \
  "old:JDRUBY_GC_AGING_SCALE=0 JDRUBY_GC_RETAIN_DEMAND=0" \
  "age2:JDRUBY_GC_AGE=2" > "$OUT" 2>&1
for t in def capfix retold old age2; do
  echo "== $t"; grep -hE "JDGC old|JDGC census|gcstat|rss_before" "$HOME/jdruby/rt24-out/gcx2ab-$t/server.log" | cut -c1-400 | tail -4
done >> "$OUT" 2>&1
echo DONE >> "$OUT"
