#!/usr/bin/env bash
# mem1: final verification on one binary (built here, release)
cd ~/jdruby/mem1 || exit 1
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A12; cargo build --release -p jdruby 2>&1 | tail -1
B=$CARGO_TARGET_DIR/release/jdruby
ls -la $B
uptime
echo "== unit"
cargo test --release -p jdruby-codegen 2>&1 | grep -E "link_and_call|test result|panicked" | head -4
echo "== cache cold/warm"
C=$(mktemp -d /tmp/mem1cacheXXXX)
for i in 1 2 3; do echo "-- run $i"; XDG_CACHE_HOME=$C JDRUBY_JIT_SERVER_LOG=1 JDRUBY_TIERLOG=1 /usr/bin/time -f "%e s %M KB" $B bench/annot/float_annot.rb 2>&1 | grep -vE "main program"; done
ls $C/jdruby-jit | wc -l
for s in kernels/mandelbrot annot/float_annot micro/method_call kernels/nbody; do
  for v in "JDRUBY_JIT_SERVER=0" "JDRUBY_JIT_CACHE=0" "XDG_CACHE_HOME=$C"; do
    best=99; for i in 1 2 3 4 5; do t=$( { /usr/bin/time -f %e env $v $B bench/$s.rb >/dev/null; } 2>&1 | tail -1); [ $(echo "$t < $best" | bc) = 1 ] && best=$t; done
    echo "$s ${v%%=*} $best"
  done
done
rm -rf $C
echo "== fork/kill"
for t in 1 2; do
  MEM1_TAG=$$ JDRUBY_JIT_CACHE=0 JDRUBY_TIER=$t JDRUBY_JIT_SERVER_LOG=1 timeout 120 $B tools/mem1_fork.rb 2>&1; echo "rc=$?"
done
echo "-- no server binary"
JDRUBY_JIT_CACHE=0 JDRUBY_JIT_SERVER_EXE=/nonexistent JDRUBY_JIT_SERVER_LOG=1 $B bench/micro/fib.rb 2>&1 | tail -2
JDRUBY_JIT_CACHE=0 JDRUBY_JIT_SERVER_EXE=/nonexistent $B tools/mem1_fork.rb 2>&1 | tail -2
echo "== conform"
for t in 0 1 2; do JDRUBY_TIER=$t timeout 1500 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1; done
JDRUBY_JIT_CACHE=0 JDRUBY_TIER=2 timeout 1500 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1
JDRUBY_JIT_SERVER=0 JDRUBY_TIER=2 timeout 1500 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1
echo "== stdlib"
bash tools/stdlib_test.sh $B 2>&1 | tail -1
JDRUBY_GC_STRESS=1 bash tools/stdlib_test.sh $B 2>&1 | tail -1
echo "== cli"
cargo test --release -p jdruby --test cli 2>&1 | grep -E "test result|FAILED|panicked" | head
echo "== bench"
uptime
python3 tools/bench.py --impl "before=env JDRUBY_JIT_SERVER=0 MIMALLOC_ARENA_EAGER_COMMIT=1 $B" --impl "jd=$B" --impl "jdnocache=env JDRUBY_JIT_CACHE=0 $B" --runs 5 2>&1 | tail -32
uptime
for s in fib nbody; do
  f=$(ls bench/*/$s.rb | head -1)
  MEM1_TAG=srv$$ JDRUBY_JIT_CACHE=0 $B $f >/dev/null & p=$!
  sleep 0.3
  for d in /proc/[0-9]*; do grep -q -- --compile-server $d/cmdline 2>/dev/null && grep -qa "MEM1_TAG=srv$$" $d/environ 2>/dev/null && grep -E "VmHWM" $d/status | sed "s/^/server($s) /"; done
  wait $p
done
sleep 4; echo "servers of this tag left after 4 s idle: $(for d in /proc/[0-9]*; do grep -qa "MEM1_TAG=srv$$" $d/environ 2>/dev/null && echo $d; done | wc -l)"
echo "== rails"
for i in 1 2 3; do echo "-- after $i"; JD=$B W=$HOME/jdruby/mem1-rails PORT=3593 bash tools/gem_rails_app.sh 2>&1 | grep -E "FAIL|fails|measure"; done
echo "-- before"; JDRUBY_JIT_SERVER=0 MIMALLOC_ARENA_EAGER_COMMIT=1 JD=$B W=$HOME/jdruby/mem1-rails PORT=3593 bash tools/gem_rails_app.sh 2>&1 | grep -E "FAIL|fails|measure"
uptime
du -sh ~/.cache/jdruby-jit 2>/dev/null
