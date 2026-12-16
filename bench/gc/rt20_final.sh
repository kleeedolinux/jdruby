#!/usr/bin/env bash
# rt20: final verification of one binary (slot dir, under nohup).
#   bash bench/gc/rt20_final.sh <outdir>
# unit x50, handback.sh (incl. pause limit), gem_rails_app x5, rails-new x100
# with debug checks, bench.py vs YJIT, Rails scoreboard 3 interleaved rounds.
set -u
O="${1:?outdir}"
[ -f ~/.cargo/env ] && . ~/.cargo/env
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-120000}"
mkdir -p "$O"
B="$HOME/jdruby/rt20-bin/jdruby"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
step unit50; bash bench/gc/rt19_unit50.sh 50 > "$O/unit50.log" 2>&1; tail -1 "$O/unit50.log" >> "$O/progress.log"
step handback; JDRUBY_GC_PAUSE_LIMIT_US=500 bash bench/gc/handback.sh "$B" 10 > "$O/handback.log" 2>&1; grep "^==" "$O/handback.log" >> "$O/progress.log"
step rails_app5; for i in 1 2 3 4 5; do timeout 3600 bash tools/gem_rails_app.sh "$B" 2>&1 | grep -h "fails:" | tail -1; done > "$O/rails_app5.log" 2>&1; cat "$O/rails_app5.log" >> "$O/progress.log"
step railsnew100
for k in 1 2 3 4; do
  JD="$B" bash bench/gc/rt18_fresh.sh "rt20f-$k" 25 JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$O/railsnew-$k.log" 2>&1 &
done
wait
cat "$O"/railsnew-*.log >> "$O/progress.log"
grep -l "check-large\|hash check" "$HOME"/jdruby/rt18-loop/rt20f-*/*.log 2>/dev/null | head >> "$O/progress.log"
step bench; python3 tools/bench.py --impl jd="$B" --runs 5 > "$O/bench.log" 2>&1; tail -30 "$O/bench.log" >> "$O/progress.log"
step scoreboard; bash bench/gc/rt20_ab.sh 3 "JDRUBY_GC_YOUNG_ROOTS=0" "JDRUBY_GC_YOUNG_ROOTS=1" yjit > "$O/scoreboard.log" 2>&1
grep -E "^==|result|gcstat|pauses (all|young)" "$O/scoreboard.log" >> "$O/progress.log"
step boot; for r in 1 2 3; do
  W="$HOME/jdruby/rt20-perfapp-jd" JD="$B" JDRUBY_LIB="$HOME/jdruby/rt20/lib:$HOME/jdruby/stdlib-4.0" OUT="$O/boot-jd$r" bash "$HOME/perf1/bench/rails/run.sh" jd boot 1 2>&1 | grep "^result"
  W="$HOME/jdruby/rt20-perfapp-cruby" YJIT=1 OUT="$O/boot-yjit$r" bash "$HOME/perf1/bench/rails/run.sh" cruby boot 1 2>&1 | grep "^result"
done >> "$O/progress.log" 2>&1
step done
