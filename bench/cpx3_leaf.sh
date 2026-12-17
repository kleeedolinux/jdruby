#!/usr/bin/env bash
# cpx3: callers of leaf symbols in a cpx3_prof.sh profile.
#   bash bench/cpx3_leaf.sh <tag> <top> <regex> [regex ...]
TAG="${1:?tag}"; TOP="${2:?top}"; shift 2
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
O="$HOME/cpx3w/prof-$TAG"
for re in "$@"; do
  echo "== leaf:$re"
  zcat "$O/script.txt.gz" | python3 "$SLOT/bench/cpx_incl.py" . "leaf:$re" "$TOP" 2>&1 | cut -c1-170
done
