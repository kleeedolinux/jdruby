#!/bin/bash
# cg22 final verification on one binary ($CARGO_TARGET_DIR/release/jdruby, cargo build --release -p jdruby)
cd ~/jdruby/cg22
B=$CARGO_TARGET_DIR/release/jdruby
R=~/jdruby/ref/bin/ruby
echo "== cg20_verify"
bash tools/cg20_verify.sh 2>&1 | grep -v "^warning\|^ *|\|^ *=\|^$\|-->\|^help\|^note" | tail -40
echo "== cli detail"
cargo test --release -p jdruby --test cli 2>&1 | grep -E "^test result|FAILED|panicked" -A4 | grep -v "^warning" | head -30
echo "== stress"
for t in 0 1; do echo "stress tier $t: $(JDRUBY_LAZY_WINDOW=0 JDRUBY_LAZY_CHECK=1 JDRUBY_LAZY_PARTIAL=1 JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | tail -1)"; done
echo "== annotation tests from jdruby build --release"
O=/tmp/cg22_aotann; mkdir -p $O
for f in tests/lang/19_annotations/*.rb; do
  n=$(basename $f .rb)
  $R -I shim/jdruby-annotations/lib $f > $O/r.txt 2>&1
  $B build --release $f -o $O/$n >/dev/null 2>&1 || { echo "$n build FAIL"; continue; }
  (cd tests/lang/19_annotations && $O/$n) > $O/j.txt 2>&1
  cmp -s $O/r.txt $O/j.txt && echo "$n aot same" || { echo "$n aot DIFF"; diff $O/r.txt $O/j.txt | head -5; }
done
rm -rf $O
echo "== small runs, poly load cost, eval yield"
bash tools/cg22_t4.sh
echo "== bench.py vs YJIT"
python3 tools/bench.py --impl jd=$B --runs 5 2>&1 | tail -25
echo "== rails x3"
export JD=$B W=$HOME/jdruby/cg22-rails PORT=3593
for r in 1 2 3; do echo "-- rails run $r"; bash tools/gem_rails_app.sh 2>&1 | grep -E "^measure|FAIL|fails:" | head -12; done
echo "== boot A/B"
MKAPP=0 bash tools/cg22_boot.sh
uptime
