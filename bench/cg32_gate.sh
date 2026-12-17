#!/usr/bin/env bash
# cg31: the gate on one binary (copy of cg30_gate.sh + opt/interp unit tests
# + rails_app with half of the HIR/.defs cache files corrupted/truncated).
# Run from a frozen tree on the box (not lane work).
#   bash bench/cg31_gate.sh <binary> <workdir>
B="${1:?binary}"; WD="${2:?workdir}"
cd "$(dirname "$0")/.." || exit 1
mkdir -p "$WD"
export CARGO_BUILD_JOBS=8
echo "== binary $(md5sum "$B" | cut -c1-8) $(uptime)"
for t in 0 1 2; do echo "conform t$t: $(JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 180 2>&1 | grep TOTAL)"; done
echo "conform lazy2+check: $(JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 180 2>&1 | grep TOTAL)"
echo "conform t1 stress: $(JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --jobs 8 --timeout 180 2>&1 | grep TOTAL)"
echo "stdlib: $(bash tools/stdlib_test.sh "$B" 2>&1 | grep -E "TOTAL|fail " | tr '\n' ' ')"
# cg32: the AOT tests need libjdruby_aot.a next to the test binary (built by `cargo build`, not `cargo test`)
cargo build --release -p jdruby > /dev/null 2>&1
echo "cli: $(cargo test --release -p jdruby 2>&1 | grep -E "^test result|FAILED|panicked" | tr '\n' ' ')"
echo "lower/ir/opt/interp: $(cargo test --release -p jdruby-lower -p jdruby-ir -p jdruby-opt -p jdruby-interp 2>&1 | grep -E "^test result|FAILED" | tr '\n' ' ')"
export XDG_CACHE_HOME="$WD/xdg"
rm -rf "$XDG_CACHE_HOME"
for m in cold warm; do echo "rails_app $m: $(JD="$B" W="$WD/railsapp" PORT=29530 bash tools/gem_rails_app.sh 2>&1 | grep -E "fails:" | tail -1)"; done
# half of the cache files: every 2nd truncated to half, every 4th overwritten with junk in the middle
i=0
for f in "$XDG_CACHE_HOME"/jdruby-hir/*.hir "$XDG_CACHE_HOME"/jdruby-hir/*.defs; do
  [ -f "$f" ] || continue
  i=$((i + 1))
  s=$(stat -c %s "$f")
  if [ $((i % 4)) = 0 ]; then dd if=/dev/urandom of="$f" bs=1 seek=$((s / 2)) count=64 conv=notrunc status=none
  elif [ $((i % 2)) = 0 ]; then truncate -s $((s / 2)) "$f"; fi
done
echo "rails_app corrupted ($i files, half damaged): $(JD="$B" W="$WD/railsapp" PORT=29531 bash tools/gem_rails_app.sh 2>&1 | grep -E "fails:" | tail -1)"
unset XDG_CACHE_HOME
echo "crash: $(JD="$B" OUT=$WD/camp bash tools/crash_campaign.sh app_flow 80 4 2>&1 | tail -3 | tr '\n' ' ')"
echo "gate done"
