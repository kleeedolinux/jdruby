#!/usr/bin/env bash
# rt19: tools/gem_rails_app.sh N times (sequential) with binary $1, lib $2;
# prints the fails/measure lines of each run. Ports differ per run.
JD="$1"; LIB="$2"; N="${3:-5}"; TAG="${4:-r}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# gem_rails_app.sh takes lib from its own tree: run a copy next to $LIB
FR="$(cd "$LIB/.." && pwd)"; mkdir -p "$FR/tools"; cp "$ROOT/tools/gem_rails_app.sh" "$FR/tools/"
for i in $(seq "$N"); do
  W="$HOME/jdruby/rt19-app-$TAG$i"; rm -rf "$W"
  out=$(JD="$JD" W="$W" PORT=$((3700 + i)) bash "$FR/tools/gem_rails_app.sh" 2>&1)
  echo "== run $i"
  echo "$out" | grep -E "FAIL|fails:|^measure" | head -12
  rm -rf "$W"
done
