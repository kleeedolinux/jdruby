#!/usr/bin/env bash
# Diff tests/openssl/<name>.rb under the reference (/usr/bin/ruby + openssl gem) vs jdruby.
#   bash tests/openssl/_diff.sh <jdruby> [names...]
J="$1"; shift
cd "$(dirname "$0")"
names="${*:-$(ls *.rb | grep -v '^_' | sed 's/\.rb$//')}"
for f in $names; do
  /usr/bin/ruby "$f.rb" > "/tmp/std9_r_$f.txt" 2>&1
  timeout 120 "$J" "$f.rb" > "/tmp/std9_j_$f.txt" 2>&1
  if cmp -s "/tmp/std9_r_$f.txt" "/tmp/std9_j_$f.txt"; then echo "PASS $f"; else echo "FAIL $f"; diff "/tmp/std9_r_$f.txt" "/tmp/std9_j_$f.txt" | head -${DIFFN:-40}; fi
done
