#!/usr/bin/env bash
# Show failing examples of ruby/spec files with the slot build.
#   tools/specfail.sh [-n LINES] file...   (run on the box from the slot checkout)
N=14
if [ "$1" = "-n" ]; then N=$2; shift 2; fi
B=${JD:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/ext/spec || exit 1
for f in "$@"; do
  echo "== $f"
  timeout 100 "$B" -O0 ../mspec/bin/mspec-run "$f" 2>&1 | grep -v "^\s*/home\|^\s*$\|mspec/\|^Finished\|^\.\+$" | head -"$N"
done
