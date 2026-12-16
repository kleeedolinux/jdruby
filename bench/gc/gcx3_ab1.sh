#!/usr/bin/env bash
# gcx3: aging-cap A/B on the Rails server (quiet lane), detached-safe.
#   nohup setsid bash bench/gc/gcx3_ab1.sh <bindir> <rounds> <outfile> &
BD="${1:?bindir}"; N="${2:-3}"; OUT="${3:?outfile}"
D="$(cd "$(dirname "$0")" && pwd)"
bash "$D/gcx2_ab.sh" "$BD" "$N" \
  "def:" \
  "cap128:JDRUBY_GC_AGING_CAP=131072" \
  "cap512:JDRUBY_GC_AGING_CAP=524288" \
  "nocp:JDRUBY_GC_CAP_PROMOTE=0" \
  "age2:JDRUBY_GC_AGING_CAP=524288 JDRUBY_GC_AGE=2" > "$OUT" 2>&1
for t in def cap128 cap512 nocp age2; do
  echo "== $t"; grep -hE "JDGC old|JDGC census|gcstat" "$HOME/jdruby/rt24-out/gcx2ab-$t/server.log" | cut -c1-400 | tail -4
done >> "$OUT" 2>&1
echo DONE >> "$OUT"
