#!/usr/bin/env bash
# cpx4 gate (copy of cpx3_gate.sh), run from a frozen copy of the slot:  bash bench/cpx4_gate.sh <binary> <out dir> [quick]
# (cli incl. AOT runs separately in the slot: cargo test --release -p jdruby --test cli)
B="${1:?binary}"; OUT="${2:?out}"; Q="${3:-}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"; cd "$SLOT" || exit 1
mkdir -p "$OUT"; P="$OUT/progress.log"; : > "$P"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
c() { python3 tools/conform.py --impl "$B" --baseline tests/baseline.json --quiet --timeout 180 2>&1 | grep -E "TOTAL|^  fail|^  crash|^  timeout" | head -8; }
for t in 0 1 2; do echo "conform t$t: $(JDRUBY_TIER=$t c | tr '\n' ' ')" >> "$P"; done
echo "conform lazy2: $(JDRUBY_LAZY_DEF=2 JDRUBY_LAZY_CHECK=1 c | tr '\n' ' ')" >> "$P"
for t in 1 2; do echo "stress t$t: $(JDRUBY_TIER=$t JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 c | tr '\n' ' ')" >> "$P"; done
echo "blocks: $(bash bench/yj7_gate_blocks.sh "$B" 2>&1 | tail -1)" >> "$P"
echo "stdlib: $(bash tools/stdlib_test.sh "$B" 2>&1 | tail -3 | tr '\n' ' ')" >> "$P"
[ -n "$Q" ] && { echo done >> "$P"; exit 0; }
echo "native: $(bash tests/native/run.sh "$B" 2>&1 | tail -1)" >> "$P"
echo "capi: $(bash tests/capi/run.sh "$B" 2>&1 | tail -1)" >> "$P"
for i in 1 2 3 4 5; do echo "rails_app $i: $(JD="$B" bash tools/gem_rails_app.sh 2>&1 | grep -E -A6 "^FAIL|^fails" | tail -12 | tr '\n' '|')" >> "$P"; done
echo "campaign: $(JD="$B" OUT="$OUT/app_flow" PORT0=29300 bash tools/crash_campaign.sh app_flow "${CAMP:-80}" 4 2>&1 | tail -2 | tr '\n' ' ')" >> "$P"
echo done >> "$P"
