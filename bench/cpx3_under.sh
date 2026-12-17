#!/usr/bin/env bash
# cpx3: bash bench/cpx3_under.sh <prof tag> <top> <regex> [regex ...]   (see cpx3_under.py)
TAG="${1:?tag}"; TOP="${2:?top}"; shift 2
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
for re in "$@"; do
  zcat "$HOME/cpx3w/prof-$TAG/script.txt.gz" | python3 "$SLOT/bench/cpx3_under.py" "$re" "$TOP" 2>&1 | cut -c1-150
done
