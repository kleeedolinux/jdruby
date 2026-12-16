#!/usr/bin/env bash
# compat1: diff test files against the reference Ruby in tiers 0/1/2 (box, slot checkout)
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
for F in "$@"; do
  ~/jdruby/ref/bin/ruby "$F" > /tmp/c1t_r.txt 2>&1
  for t in 0 1 2; do
    JDRUBY_TIER=$t timeout 30 "$B" "$F" > /tmp/c1t_j.txt 2>&1
    if cmp -s /tmp/c1t_r.txt /tmp/c1t_j.txt; then echo "OK   T$t $F"; else echo "DIFF T$t $F"; diff /tmp/c1t_r.txt /tmp/c1t_j.txt | head -10; fi
  done
done
