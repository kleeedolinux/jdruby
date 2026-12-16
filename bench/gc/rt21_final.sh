#!/usr/bin/env bash
# rt21: final verification of one binary (non-lane parts), run from the slot dir under nohup:
#   bash bench/gc/rt21_final.sh <outdir> <bindir-with-jdruby>
# gc unit tests x50, handback.sh, gem_rails_app.sh x5, fresh rails-new x104 (8 x 13) with
# JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1.
set -u
O="${1:?outdir}"; BD="${2:?bindir}"; B="$BD/jdruby"
[ -f ~/.cargo/env ] && . ~/.cargo/env
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never
export JDRUBY_GC_WATCHDOG_MS="${JDRUBY_GC_WATCHDOG_MS:-120000}"
mkdir -p "$O"
step() { echo "$(date +%T) $1 (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
step unit50
ok=0; bad=0
for i in $(seq 50); do
  if cargo test --release -p jdruby-gc > "$O/unit-$i.log" 2>&1 && grep -q "test result: ok. 3" "$O/unit-$i.log"; then ok=$((ok+1)); rm -f "$O/unit-$i.log"; else bad=$((bad+1)); fi
done
echo "unit x50: ok=$ok bad=$bad" >> "$O/progress.log"
step handback; timeout 7200 bash bench/gc/handback.sh "$B" 20 > "$O/handback.log" 2>&1; cat "$O/handback.log" >> "$O/progress.log"
step rails_app5
for i in 1 2 3 4 5; do
  JD="$B" W="$HOME/jdruby/rt21-railsapp$i" PORT=$((41000 + i * 7 + RANDOM % 900)) timeout 3600 bash tools/gem_rails_app.sh > "$O/rails_app$i.log" 2>&1
  echo "rails_app $i: $(grep -h 'fails:' "$O/rails_app$i.log" | tail -1)" >> "$O/progress.log"
  rm -rf "$HOME/jdruby/rt21-railsapp$i"
done
step railsnew104
for k in 1 2 3 4 5 6 7 8; do
  JD="$B" bash bench/gc/rt18_fresh.sh "rt21-fin$k" 13 JDRUBY_HASH_CHECK=1 JDRUBY_GC_CHECK_LARGE=1 > "$O/railsnew-$k.log" 2>&1 &
done
wait
cat "$O"/railsnew-*.log >> "$O/progress.log"
step done
