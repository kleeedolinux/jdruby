#!/usr/bin/env bash
# compat6: build the slot (release) and run given test files on CRuby 4.0.9 and jdruby t0/1/2, diff.
#   bash tools/compat6_t.sh [--nobuild] file.rb...
if [ "$1" = --nobuild ]; then shift; else
  cargo build --release -q -p jdruby 2>&1 | grep -E "^error" -A7 | head -40
fi
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
export JDRUBY_LIB=${JDRUBY_LIB:-$PWD/lib:$HOME/jdruby/stdlib-4.0}
for f in "$@"; do
  d=$(dirname $f); n=$(basename $f)
  (cd $d && timeout 120 ~/jdruby/ref/bin/ruby $n > /tmp/compat6_t_ref.txt 2>&1)
  for t in 0 1 2; do
    (cd $d && JDRUBY_TIER=$t timeout 120 $B $n > /tmp/compat6_t_jd$t.txt 2>&1)
    if cmp -s /tmp/compat6_t_ref.txt /tmp/compat6_t_jd$t.txt; then echo "$f t$t SAME"; else echo "$f t$t DIFF"; diff /tmp/compat6_t_ref.txt /tmp/compat6_t_jd$t.txt | head -20; fi
  done
done
