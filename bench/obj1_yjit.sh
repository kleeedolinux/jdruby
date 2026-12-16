#!/usr/bin/env bash
# obj1: CRuby 4.0.9 + YJIT as a benchmark "binary" for obj1_ab.sh.
exec "$HOME/cmp1/ruby/bin/ruby" --yjit "$@"
