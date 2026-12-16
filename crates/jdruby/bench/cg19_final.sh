#!/usr/bin/env bash
# cg19: hand-back checks + measurements on one exact binary, from a
# snapshot dir. Usage: cg19_final.sh <logdir>   (from the snapshot root)
set -u
# no precompiled library during the first part
rm -f "$CARGO_TARGET_DIR/release/jdruby-precomp.so"
L=${1:?logdir}
mkdir -p "$L"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:?}
cargo build --release -p jdruby > "$L/build.log" 2>&1 || { echo BUILD FAILED >> "$L/summary.txt"; exit 1; }
B=$CARGO_TARGET_DIR/release/jdruby
sha256sum "$B" > "$L/binary.sha"
echo "load: $(uptime)" > "$L/load.txt"
cargo test --release -p jdruby --test cli -p jdruby-codegen -p jdruby-opt -p jdruby-interp -p jdruby-baseline -p jdruby-ir -p jdruby-lower > "$L/cargo_test.log" 2>&1
grep -E "test result|FAILED|panicked" "$L/cargo_test.log" > "$L/cargo_test.sum"
# measurements without the precompiled library first
python3 crates/jdruby/bench/aotmeasure.py "$B" 5 > "$L/aotmeasure.txt" 2>&1
for f in bench/micro/fib.rb bench/micro/string_build.rb bench/kernels/binary_trees.rb; do
  B=$B python3 crates/jdruby/bench/tm.py 7 "$f" base yjit > "$L/tm_$(basename $f .rb).txt" 2>&1
done
bash crates/jdruby/bench/memrails.sh "$B" > "$L/memrails_release_on.txt" 2>&1
JDRUBY_RELEASE_HIR=0 bash crates/jdruby/bench/memrails.sh "$B" > "$L/memrails_release_off.txt" 2>&1
python3 tools/bench.py --runs 5 --impl jd="$B" > "$L/bench.txt" 2>&1
bash crates/jdruby/bench/checks.sh "$B" "$L/checks" > /dev/null 2>&1
bash crates/jdruby/bench/blsame.sh "$B" > "$L/blsame.txt" 2>&1
for i in 1 2 3 4 5 6 7 8 9 10; do bash crates/jdruby/bench/reaper.sh "$B" >> "$L/reaper.txt" 2>&1; done
JD=$B bash tools/gem_rails_new.sh minimal > "$L/railsnew.txt" 2>&1
# precompiled library: build it next to the binary, then -e 1 / require / Rails
/usr/bin/time -f "build-lib %e s %M KB" "$B" build-lib > "$L/buildlib.txt" 2>&1
ls -la "$(dirname "$B")/jdruby-precomp.so" >> "$L/buildlib.txt" 2>&1
printf 'require "json"\nrequire "set"\nrequire "erb"\nrequire "optparse"\nrequire "logger"\nrequire "time"\np JSON.generate([1])\n' > "$L/req.rb"
printf '1\n' > "$L/e1.rb"
for f in "$L/e1.rb" "$L/req.rb"; do
  B=$B python3 crates/jdruby/bench/tm.py 9 "$f" base JDRUBY_PRECOMP=0 > "$L/precomp_$(basename $f .rb).txt" 2>&1
done
bash crates/jdruby/bench/memrails.sh "$B" > "$L/memrails_precomp.txt" 2>&1
echo DONE > "$L/done"
