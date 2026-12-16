#!/usr/bin/env bash
# Run the first N lines of a Ruby file for growing N; print the first N that crashes (rc>=128).
#   bash std14_bisect_lines.sh <jdruby> <file.rb>
JD="$1"; F="$2"; T=$(mktemp --suffix=.rb)
n=$(wc -l < "$F")
for i in $(seq 1 "$n"); do
  head -n "$i" "$F" > "$T"
  "$JD" "$T" > /dev/null 2>&1; rc=$?
  if [ "$rc" -ge 128 ]; then echo "crash rc=$rc at line $i: $(sed -n "${i}p" "$F")"; rm -f "$T"; exit 0; fi
done
echo "no crash"; rm -f "$T"
