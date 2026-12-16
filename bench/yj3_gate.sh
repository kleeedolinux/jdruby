#!/usr/bin/env bash
# yj3: build (frame pointers) + gate in the current slot. Tests are bench/yj3_*_test.rbt (not .rb: tools/bench.py would run them as benchmarks).
#   bash bench/yj3_gate.sh [quick] [install]   (install: copy binary+lib to ~/yj3/bin, ~/yj3/lib)
set -u
SLOT=$(pwd)
RUSTFLAGS="-C force-frame-pointers=yes" cargo build --release -p jdruby 2>&1 | grep -E "^error|Finished" -A4 | head -30
B=$CARGO_TARGET_DIR/release/jdruby
[ -x "$B" ] || { echo "no binary"; exit 1; }
case " $* " in *" install "*)
  mkdir -p ~/yj3/bin; cp "$B" ~/yj3/bin/jdruby.new && mv ~/yj3/bin/jdruby.new ~/yj3/bin/jdruby
  rm -rf ~/yj3/lib; cp -r lib ~/yj3/lib ;;
esac
export JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0
T=/tmp/yj3_gate_$$; mkdir -p $T
for f in bench/yj3_*_test.rbt; do
  ~/jdruby/ref/bin/ruby "$f" > $T/ref.txt 2>&1
  for t in 0 1 2; do JDRUBY_TIER=$t $B "$f" > $T/t$t.txt 2>&1; cmp -s $T/ref.txt $T/t$t.txt && echo "$f tier $t OK" || { echo "$f tier $t DIFF"; diff $T/ref.txt $T/t$t.txt | head -5; }; done
  JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 $B "$f" > $T/s.txt 2>&1; cmp -s $T/ref.txt $T/s.txt && echo "$f stress OK" || echo "$f stress DIFF"
done
rm -rf $T
case " $* " in *" quick "*) exit 0 ;; esac
for t in 0 1 2; do JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL; done
JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL
bash tools/stdlib_test.sh $B 2>&1 | tail -2
cargo test --release -p jdruby --test cli 2>&1 | grep -E "^test result|FAILED|panicked" | head -5
