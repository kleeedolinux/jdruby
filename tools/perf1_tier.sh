#!/usr/bin/env bash
# perf1: tier statistics for the Rails server (box): bash perf1_tier.sh [extra env...]
cd ~/perf1
O=~/perf1/runs/tier; rm -rf "$O"
env "$@" JDRUBY_TIERLOG=1 JDRUBY_BLPROF=1 JDRUBY_STATS=1 JDRUBY_MEM_STATS=1 JDRUBY_GC_STATS=1 OUT=$O timeout 300 bash bench/rails/run.sh jd server 20 20
L=$O/server.log
echo "llvm compiles: $(grep -ac 'jdruby tier: compiled' $L) (with loop entry: $(grep -a 'jdruby tier: compiled' $L | grep -c 'loop entry'))"
echo "llvm compile failures: $(grep -ac 'jdruby tier: compile of' $L)"
echo "deopts: $(grep -ac 'jdruby tier: deopt' $L); recompiles: $(grep -ac 'jdruby tier: recompiling' $L); retired: $(grep -ac 'jdruby tier: retired' $L)"
echo "deopt reasons:"; grep -a 'jdruby tier: deopt' $L | sed -E 's/.*: ([^:]*) \(#[0-9]+\)$/\1/' | sed -E 's/[0-9]+/N/g' | sort | uniq -c | sort -rn | head -15
echo "llvm compile ms total: $(grep -a 'jdruby tier: compiled' $L | sed -E 's/.* ([0-9.]+) ms$/\1/' | awk '{s+=$1} END {print s}')"
echo "compiled functions (first 25):"; grep -a 'jdruby tier: compiled' $L | head -25 | cut -c1-200
echo "blprof (baseline slow-path op executions, top 30):"; grep -a '^blprof\|^bl ' $L | sort -k2 -n -r | head -30
grep -a '^jdruby stats\|^JDMEM\|^JDGC: ' $L
