#!/usr/bin/env bash
# yj9: run the first N lines of a Ruby file for N = 1.. until it crashes.
B=$1; f=$2; max=$(wc -l < "$f")
for n in $(seq 1 $max); do
  head -n $n "$f" > /tmp/yj9_bis.rb
  timeout 60 $B /tmp/yj9_bis.rb > /dev/null 2>&1
  rc=$?
  if [ $rc -ge 128 ] || [ $rc = 124 ]; then echo "crash rc=$rc at line $n:"; sed -n "${n}p" "$f"; exit; fi
done
echo "no crash"
