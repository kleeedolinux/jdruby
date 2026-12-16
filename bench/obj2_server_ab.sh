#!/usr/bin/env bash
# obj2: interleaved server A/B (bench/rails/run.sh jd server) on one binary by env.
#   bash bench/obj2_server_ab.sh <bin> <W> <rounds> <secs> <warm> "ENV=a" "ENV=b" ...
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$1"; W="$2"; R="$3"; S="$4"; WARM="$5"; shift 5; ENVS=("$@")
for r in $(seq 1 "$R"); do
  for e in "${ENVS[@]}"; do
    echo "== round $r [$e]"
    env $e JD="$B" W="$W" PORT=$((4400 + RANDOM % 500)) JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" \
      timeout 900 bash "$ROOT/bench/rails/run.sh" jd server "$S" "$WARM" 2>&1 | grep -E "^result" | cut -c1-400
  done
done
