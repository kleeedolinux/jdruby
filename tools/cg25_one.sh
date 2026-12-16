#!/usr/bin/env bash
# cg25: one `rails runner 1` of the slot binary in cg25w with extra env, prints stderr tail.
#   bash tools/cg25_one.sh <bin> [ENV=V ...]
set -u
B="${1:?bin}"; shift
W="$HOME/jdruby/cg25w"; S="$HOME/jdruby/cg25"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" JDRUBY_LIB="$S/lib:$HOME/jdruby/stdlib-4.0"
D="$(mktemp -d)"; ln -s "$B" "$D/jdruby"; export PATH="$D:$PATH"
cd "$W/app" && timeout 120 env "$@" "$D/jdruby" bin/rails runner 1 > /tmp/cg25_one.out 2>&1; echo "rc=$?"
rm -rf "$D"
grep -vE "^\s*$" /tmp/cg25_one.out | tail -${TAILN:-60}
