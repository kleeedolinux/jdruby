#!/usr/bin/env bash
# mem1: bench table before (in-process LLVM, late mimalloc option) vs after
cd ~/jdruby/mem1 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
uptime
python3 tools/bench.py --impl "before=env JDRUBY_JIT_SERVER=0 MIMALLOC_ARENA_EAGER_COMMIT=1 $B" --impl "jd=$B" --runs 5 2>&1 | tail -30
uptime
# compile-server RSS (separate process) while a benchmark runs
for s in fib nbody; do
  f=$(ls bench/*/$s.rb | head -1)
  MEM1_TAG=srv$$ $B $f >/dev/null & p=$!
  sleep 0.3
  for d in /proc/[0-9]*; do grep -q -- --compile-server $d/cmdline 2>/dev/null && grep -qa "MEM1_TAG=srv$$" $d/environ 2>/dev/null && grep -E "VmHWM" $d/status | sed "s/^/server($s) /"; done
  wait $p
done
uptime
