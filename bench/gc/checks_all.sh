#!/usr/bin/env bash
# Every hand-back check of a GC/runtime round, in order, from a snapshot dir
# (run under nohup; one log file per check in <outdir>):
#   bash bench/gc/checks_all.sh <binary-named-jdruby> <outdir> [test-binaries...]
# LOOPS (default 300): testloop runs per test binary.
set -u
J="${1:?usage: checks_all.sh <binary> <outdir> [test-binaries...]}"; O="$2"; shift 2
# nohup launches do not get the login environment: the same variables
# tools/box.sh exports (rt16's bench.log/av.log came out empty without them)
[ -f ~/.cargo/env ] && . ~/.cargo/env
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never
# a hang becomes an abort with a thread dump
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-60000}"
LOOPS="${LOOPS:-300}"
mkdir -p "$O"
step() { echo "$(date +%T) start $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
step env; { echo "PATH=$PATH"; command -v python3 ruby cargo; "$J" -e 'p 1'; } > "$O/env.log" 2>&1
step handback; bash bench/gc/handback.sh "$J" 10 > "$O/hb-default.log" 2>&1
step testloop; [ $# -gt 0 ] && bash bench/gc/testloop.sh "$LOOPS" "$@" > "$O/testloop.log" 2>&1
step av; bash bench/gc/repro/av_polymorphic.sh "$J" 20 > "$O/av.log" 2>&1
step bench; python3 tools/bench.py --runs 5 --impl jd="$J" > "$O/bench.log" 2>&1
step run; bash bench/gc/run.sh "$J" > "$O/run.log" 2>&1
step small; bash bench/gc/small.sh "$J" > "$O/small.log" 2>&1
step pauses; for i in 1 2 3 4 5; do JDRUBY_GC_PAUSE_LIMIT_US=500 bash bench/gc/pauses.sh "$J"; done > "$O/pauses.log" 2>&1
step mem; bash bench/gc/mem.sh "$J" > "$O/mem.log" 2>&1
step hb-t0; JDRUBY_GC_THREADS=0 bash bench/gc/handback.sh "$J" 3 > "$O/hb-t0.log" 2>&1
step hb-t4; JDRUBY_GC_THREADS=4 bash bench/gc/handback.sh "$J" 3 > "$O/hb-t4.log" 2>&1
step soak; bash bench/gc/soak.sh "$J" 3 50 > "$O/soak.log" 2>&1
step done
