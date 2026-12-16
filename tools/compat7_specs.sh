#!/usr/bin/env bash
# compat7: run ruby/spec files on a binary and print failure headlines.
#   bash tools/compat7_specs.sh <jdruby> <lib> <spec file...>   (N=lines per file, default 40)
B=$1; L=$2; shift 2
export JDRUBY_LIB=$L:$HOME/jdruby/stdlib-4.0
cd ~/jdruby/ext/spec || exit 1
for f in "$@"; do
  out=$(timeout 300 "$B" ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1)
  echo "#### $f :: $(echo "$out" | grep -a 'examples,')"
  echo "$out" | grep -aA3 -E '^[0-9]+\)$' | grep -av '^--$' | grep -av '^[0-9]+)$' | head -${N:-40}
done
