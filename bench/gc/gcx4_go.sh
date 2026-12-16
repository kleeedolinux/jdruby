#!/usr/bin/env bash
# gcx4: freeze the slot tree + binary and start the gate and the lane jobs
# detached. Run in the box slot after a build:
#   bash bench/gc/gcx4_go.sh <tag> <gate mode: quick|full|long> [lane: 0|1]
# Output: ~/gcx4w/<tag>/{gate/progress.log, ab.txt, micro.txt}
TAG="${1:?tag}"; MODE="${2:-full}"; LANE="${3:-1}"
W="$HOME/gcx4w/$TAG"; T="$W/tree"
mkdir -p "$W/bin" "$T"
cp "$CARGO_TARGET_DIR/release/jdruby" "$W/bin/jdruby"
for d in tools tests lib bench shim include; do rm -rf "$T/$d"; cp -r "$PWD/$d" "$T/$d"; done
cd "$T" || exit 1
setsid -f nohup bash bench/gc/gcx3_gate.sh "$W/bin" "$W/gate" "$MODE" > /dev/null 2>&1 < /dev/null
if [ "$LANE" = 1 ]; then
  setsid -f nohup bash bench/gc/gcx4_lane.sh "$W" > "$W/lane.log" 2>&1 < /dev/null
fi
echo "started $TAG md5 $(md5sum "$W/bin/jdruby" | cut -c1-8)"
