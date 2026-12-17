#!/usr/bin/env bash
# gcx5: freeze the slot tree + binary and start the gate and/or the lane A/B
# detached. Run in the box slot after a build:
#   bash bench/gc/gcx5_go.sh <tag> <gate: none|quick|full|long> <lane rounds: 0..n> ["name:VAR=val ..." ...]
# The lane A/B compares "def:" with the given variants (gcx2_ab.sh).
# Output: ~/gcx5w/<tag>/{gate/progress.log, ab.txt, micro.txt}
TAG="${1:?tag}"; MODE="${2:-full}"; LANE="${3:-0}"; shift 3
W="$HOME/gcx5w/$TAG"; T="$W/tree"
mkdir -p "$W/bin" "$T"
cp "$CARGO_TARGET_DIR/release/jdruby" "$W/bin/jdruby"
for d in tools tests lib bench shim include; do rm -rf "$T/$d"; cp -r "$PWD/$d" "$T/$d"; done
cd "$T" || exit 1
if [ "$MODE" != none ]; then
  setsid -f nohup bash bench/gc/gcx5_gate.sh "$W/bin" "$W/gate" "$MODE" > /dev/null 2>&1 < /dev/null
fi
if [ "$LANE" != 0 ]; then
  setsid -f nohup bash bench/gc/gcx5_lane.sh "$W" "$LANE" "$@" > "$W/lane.log" 2>&1 < /dev/null
fi
echo "started $TAG md5 $(md5sum "$W/bin/jdruby" | cut -c1-8)"
