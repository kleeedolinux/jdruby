#!/usr/bin/env bash
# compat8: lines of a "name | cr <result> | jd <result>" table whose two results differ.
#   bash tools/compat8_coldiff.sh puma.txt
awk -F' [|] ' '{ c=$2; j=$3; sub(/^cr /, "", c); sub(/^jd /, "", j); if (c != j) print }' "$@"
