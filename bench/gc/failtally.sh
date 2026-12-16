#!/usr/bin/env bash
# Run a test binary N times (per-run kill after TL s) and tally failing
# tests and panic messages.   bash bench/gc/failtally.sh <runs> <binary> [args]
set -u
N="$1"; T="$2"; shift 2
TL="${TL:-180}"
ok=0; hang=0; out=/tmp/ft.$$
: > $out.all
for i in $(seq "$N"); do
  timeout -s KILL "$TL" "$T" --test-threads 4 "$@" > $out 2>&1; rc=$?
  if [ $rc -eq 0 ]; then ok=$((ok + 1)); elif [ $rc -eq 137 ]; then hang=$((hang + 1)); echo "HANG: $(grep -oE '^test [^ ]+ \.\.\. *$' $out | tr '\n' ' ')" >> $out.all; fi
  grep -A1 "panicked at" $out | grep -v "^--" | paste - - | sed -E 's/\([0-9]+\)//' >> $out.all
done
echo "ok=$ok/$N hangs=$hang"
sort $out.all | uniq -c | sort -rn | head -20
rm -f $out $out.all
