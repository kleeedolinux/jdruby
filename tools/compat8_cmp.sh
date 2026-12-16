#!/usr/bin/env bash
# compat8: diff CRuby vs the slot binary on the given test files (run in the slot).
for f in "$@"; do
  ~/jdruby/ref/bin/ruby "$f" > /tmp/c8r.txt 2>&1
  JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0 $CARGO_TARGET_DIR/release/jdruby "$f" > /tmp/c8j.txt 2>&1
  if cmp -s /tmp/c8r.txt /tmp/c8j.txt; then echo "SAME $f"; else echo "DIFF $f"; diff /tmp/c8r.txt /tmp/c8j.txt | head -${DL:-30}; fi
done
