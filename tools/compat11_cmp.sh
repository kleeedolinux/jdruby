#!/usr/bin/env bash
# compat11: compare test files between CRuby 4.0.9 and the slot binary at tiers 0 and 2.
#   bash tools/compat11_cmp.sh tests/lang/compat11_x.rb ...
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
export JDRUBY_LIB=${JDRUBY_LIB:-$PWD/lib}
for f in "$@"; do
  timeout 30 ~/jdruby/ref/bin/ruby "$f" > /tmp/c11_ref.txt 2>&1
  for t in 0 2; do
    JDRUBY_TIER=$t timeout 30 $B "$f" > /tmp/c11_jd$t.txt 2>&1
    if cmp -s /tmp/c11_ref.txt /tmp/c11_jd$t.txt; then echo "SAME t$t $f"; else echo "DIFF t$t $f"; diff /tmp/c11_ref.txt /tmp/c11_jd$t.txt | head -${DL:-20}; fi
  done
done
