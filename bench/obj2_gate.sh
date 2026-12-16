#!/usr/bin/env bash
# obj2: the landing gate on a slot binary. bash bench/obj2_gate.sh <bin> [W dir for gem_rails_app]
GW="${2:-$HOME/jdruby/obj2-gw}"
# Rails binstubs run `jdruby` from PATH: the binary must be named jdruby
BD=$(mktemp -d); ln -sf "$1" "$BD/jdruby"; B="$BD/jdruby"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"; cd "$ROOT"
export JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0
echo "load $(cut -d' ' -f1 /proc/loadavg)"
for t in 0 1 2; do echo "tier $t: $(JDRUBY_TIER=$t timeout 1500 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"; done
echo "stress t1: $(JDRUBY_TIER=1 JDRUBY_GC_STRESS=1 timeout 2400 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet | grep TOTAL)"
echo "stdlib: $(timeout 1800 bash tools/stdlib_test.sh $B 2>&1 | tail -1)"
echo "capi: $(timeout 1200 bash tests/capi/run.sh $B 2>&1 | tail -1)"
echo "native: $(STRESS=1 timeout 900 bash tests/native/run.sh $B 2>&1 | tail -1)"
echo "cli: $(timeout 2400 cargo test --release -p jdruby --test cli 2>&1 | grep -E '^test result|FAILED|panicked' | head -5)"
rm -rf "$GW"; mkdir -p "$GW"
echo "rails: $(JD=$B W=$GW PORT=$((4100 + RANDOM % 800)) timeout 2400 bash tools/gem_rails_app.sh 2>&1 | grep -E 'fails:' | tail -1)"
echo "load $(cut -d' ' -f1 /proc/loadavg)"
