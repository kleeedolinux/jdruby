#!/usr/bin/env bash
# spec10 helper: pre-landing checks on the slot build (run on the box from the slot checkout).
B=$CARGO_TARGET_DIR/release/jdruby
echo "== cargo test"
cargo test --release -p jdruby-lower -p jdruby-syntax -p jdruby-core 2>&1 | grep -E "^test result|FAILED|panicked" | head -20
for t in 0 1 2; do
  echo "== conform tier $t"
  JDRUBY_TIER=$t python3 tools/conform.py --impl "$B" --baseline tests/baseline.json 2>&1 | tail -3
done
echo "== stdlib"
bash tools/stdlib_test.sh "$B" 2>&1 | tail -2
echo "== rails smokes"
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0
for f in rails rails_ar; do
  echo "-- $f"; timeout 900 "$B" tests/gems/$f.rb > /tmp/s10_$f.txt 2>&1; echo "rc=$? ok=$(grep -c "ok" /tmp/s10_$f.txt)"; grep -E "fails:" /tmp/s10_$f.txt
done
