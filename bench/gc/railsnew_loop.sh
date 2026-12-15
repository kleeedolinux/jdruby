#!/usr/bin/env bash
# `tools/gem_rails_new.sh minimal` N times in a row (hand-back check):
#   bash bench/gc/railsnew_loop.sh <binary-named-jdruby> [N]
# The binary's file name must be `jdruby` (Rails writes it into bin/ shebangs).
set -u
J="$1"; N="${2:-20}"
bad=0
for i in $(seq "$N"); do
  o=$(W=$HOME/jdruby/railsnew-rt10h JD="$J" bash tools/gem_rails_new.sh minimal 2>&1)
  if echo "$o" | grep -q '^FAIL'; then
    bad=$((bad+1)); echo "run $i:"; echo "$o" | grep -A8 '^FAIL' | head -10
  else
    echo "run $i ok"
  fi
done
echo "rails new minimal: $bad failures in $N runs"
