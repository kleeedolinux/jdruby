#!/usr/bin/env bash
# compat5: compare test files under CRuby and JDRuby tiers 0/1/2 ($B = binary, default slot build).
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
for T in "$@"; do
  ~/jdruby/ref/bin/ruby "$T" > /tmp/c5cmp_ref.txt 2>&1
  ok=1
  for t in 0 1 2; do
    JDRUBY_TIER=$t timeout 600 "$B" "$T" > /tmp/c5cmp_jd$t.txt 2>&1
    if ! cmp -s /tmp/c5cmp_ref.txt /tmp/c5cmp_jd$t.txt; then ok=0; echo "DIFF $T tier $t"; diff /tmp/c5cmp_ref.txt /tmp/c5cmp_jd$t.txt | head -20; fi
  done
  [ $ok = 1 ] && echo "SAME $T"
done
