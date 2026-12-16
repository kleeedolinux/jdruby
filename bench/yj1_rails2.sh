#!/usr/bin/env bash
# yj1: perf1's harness (bench/rails) with my binary and my own app dir, BBV
# off/on interleaved, then one profiled BBV=1 run (box only)
set -u
export JD=$CARGO_TARGET_DIR/release/jdruby
export W=$HOME/jdruby/yj1-perfapp
export JDRUBY_LIB=$HOME/jdruby/yj1/lib:$HOME/jdruby/stdlib-4.0
export PORT=3811
if [ ! -d "$W/app" ]; then
  bash bench/rails/setup.sh jd "$W" 2>&1 | grep -E "fails:|FAIL" | tail -3
fi
for r in 1 2 3; do
  for e in 0 1; do
    echo "--- round $r BBV=$e"
    JDRUBY_BBV=$e bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E "^result" | tail -2
  done
done
echo "--- profile BBV=1"
JDRUBY_BBV=1 JDRUBY_BBV_STATS=1 JDRUBY_BLPROF=1 OUT=$W/prof bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E "^result" | tail -2
grep -h -A22 "bbv stats" $W/prof/*.log | head -24
grep -h "blprof" $W/prof/*.log | head -25
for m in boot test; do
  for e in 0 1; do
    echo "--- $m BBV=$e"
    JDRUBY_BBV=$e bash bench/rails/run.sh jd $m 3 2>&1 | grep -E "^result" | tail -3
  done
done
