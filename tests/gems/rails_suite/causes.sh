#!/usr/bin/env bash
# Group the failures/errors of a Rails suite run by message (for the cause table in
# tests/gems-status.md).   bash tests/gems/rails_suite/causes.sh ~/jdruby/rails-suite-<tag>/<component>
# Prints "<count> <kind> <file> | <first message line>" sorted by count, plus files without summary.
D="${1:?usage: causes.sh <suite-dir>}"
for log in "$D"/logs/*.log; do
  f=$(basename "$log" .log)
  awk -v f="$f" '
    /^ *([0-9]+\) )?(Failure|Error):$/ { kind = ($0 ~ /Error:$/) ? "E" : "F"; want = 2; next }
    want == 2 { want = 1; next }               # test name line
    want == 1 { m = $0; gsub(/0x[0-9a-f]+/, "0x", m); gsub(/#<[^>]*>/, "#<..>", m);
                print kind " " f " | " substr(m, 1, 160); want = 0 }
  ' "$log"
done | sort | uniq -c | sort -rn
echo "--- files without summary:"
awk '$3 == "-" { print $1, $2 }' "$D/summary.txt"
