#!/usr/bin/env bash
# cg18: run activerecord test/cases/reaper_test.rb N times (box) and print rc +
# summary line per run. Usage: reaper.sh <binary> [N] [test file]; extra env
# (JDRUBY_*) is passed through; [component] defaults to activerecord. Needs the rails suite setup of
# tools/gem_rails_suite.sh (ARCONN=sqlite3).
B=${1:?binary}; N=${2:-4}; F=${3:-test/cases/reaper_test.rb}; C=${4:-activerecord}
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
export ARCONN=sqlite3 TMO=${TMO:-120}
for i in $(seq 1 "$N"); do
  O=$(mktemp -d)
  JD="$B" OUT="$O" bash "$ROOT/tools/gem_rails_suite.sh" "$C" "$F" > /dev/null 2>&1
  echo "run $i: $(cat "$O/summary.txt")"
  L=$(ls "$O"/logs/*.log | head -1)
  grep -aE "Error|SEGV|signal|uninitialized|jdruby:|panicked|abort|fatal" "$L" | head -6 | cut -c1-240
  rm -rf "$O"
done
