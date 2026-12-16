#!/usr/bin/env bash
# compat8: run ruby/spec files with the slot binary (cwd = ~/jdruby/ext/spec), failures only.
#   bash tools/compat8_spec1.sh core/io/write_spec.rb ...
S=$PWD
B=$CARGO_TARGET_DIR/release/jdruby
export JDRUBY_LIB=$S/lib:$HOME/jdruby/stdlib-4.0
cd ~/jdruby/ext/spec || exit 1
for f in "$@"; do
  echo "=== $f"
  timeout ${TMO:-300} $B -O0 ~/jdruby/ext/mspec/bin/mspec-run ${MSF:-} "$f" 2>&1 | grep -av '^\s*/.*\.rb:[0-9]*:in' | tail -n ${TL:-60}
done
