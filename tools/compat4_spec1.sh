#!/usr/bin/env bash
# compat4: one ruby/spec file under jdruby (or `ref`) with mspec-run, failures shown.
#   bash tools/compat4_spec1.sh <jdruby|ref> <spec path relative to ~/jdruby/ext/spec> [more]
WHO=$1; shift
cd ~/jdruby/ext/spec || exit 1
if [ "$WHO" = ref ]; then B=~/jdruby/ref/bin/ruby; else B=${JD:-$CARGO_TARGET_DIR/release/jdruby}; fi
for f in "$@"; do
  timeout -k 5 ${TMO:-120} "$B" ~/jdruby/ext/mspec/bin/mspec-run "$f" < /dev/null 2>&1 | tail -${N:-60}
done
