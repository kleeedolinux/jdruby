#!/usr/bin/env bash
# al1: quick gate on a frozen binary. bash bench/al1_gate.sh BIN  (run from the slot)
B=$1
for t in 0 1 2; do echo "conform t$t $(JDRUBY_TIER=$t python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --timeout 120 | grep TOTAL)"; done
for t in 1 2; do echo "stress t$t $(JDRUBY_TIER=$t JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --timeout 120 | grep TOTAL)"; done
for t in 0 2; do echo "hashcheck t$t $(JDRUBY_TIER=$t JDRUBY_HASH_CHECK=1 python3 tools/conform.py --impl $B --baseline tests/baseline.json --quiet --timeout 120 | grep TOTAL)"; done
bash bench/yj7_gate_blocks.sh $B 2>&1 | tail -1
for f in tests/lang/al1_*.rb; do ~/jdruby/ref/bin/ruby $f > /tmp/al1_g_ref.txt 2>&1
  for t in 0 1 2; do for s in 0 1; do JDRUBY_TIER=$t JDRUBY_GC_STRESS=$s JDRUBY_GC_VERIFY=$s $B $f > /tmp/al1_g_o.txt 2>&1
    cmp -s /tmp/al1_g_ref.txt /tmp/al1_g_o.txt || echo "DIFF $f t$t s$s"; done; done; done
echo gate-done
