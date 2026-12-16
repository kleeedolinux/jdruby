#!/usr/bin/env bash
# rt20: Rails scoreboard in the quiet lane (tools/quiet.sh), interleaved:
# jd with JDRUBY_GC_YOUNG_ROOTS=0 / =1, CRuby+YJIT; server 20+20 s.
#   bash bench/gc/rt20_qsb.sh <rounds> <outdir>
R="${1:-3}"; O="${2:-$HOME/jdruby/rt20-qsb}"; mkdir -p "$O"
H="$HOME/perf1/bench/rails/run.sh"
JD="$HOME/jdruby/rt20-bin/jdruby"
LIB="$HOME/jdruby/rt20/lib:$HOME/jdruby/stdlib-4.0"
[ -d "$HOME/jdruby/rt20-perfapp-cruby" ] || cp -r "$HOME/perf1/apps/cruby" "$HOME/jdruby/rt20-perfapp-cruby"
for r in $(seq "$R"); do
  for y in 0 1; do
    echo "== round $r jd YOUNG_ROOTS=$y load $(cut -d' ' -f1-3 /proc/loadavg)"
    bash tools/quiet.sh env W="$HOME/jdruby/rt20-perfapp-jd" JD="$JD" JDRUBY_LIB="$LIB" JDRUBY_GC_YOUNG_ROOTS=$y JDRUBY_GC_STATS=1 \
      PORT=$((20000 + RANDOM % 9000)) OUT="$O/jd$y-$r" bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
    grep -h "JDGC pauses young\|JDGC pauses all" "$O/jd$y-$r/server.log"
  done
  echo "== round $r yjit load $(cut -d' ' -f1-3 /proc/loadavg)"
  bash tools/quiet.sh env W="$HOME/jdruby/rt20-perfapp-cruby" YJIT=1 PORT=$((30000 + RANDOM % 9000)) OUT="$O/yjit-$r" bash "$H" cruby server 20 20 2>&1 | grep -E "^result|gcstat"
done
for r in $(seq "$R"); do
  bash tools/quiet.sh env W="$HOME/jdruby/rt20-perfapp-jd" JD="$JD" JDRUBY_LIB="$LIB" OUT="$O/boot-jd$r" bash "$H" jd boot 1 2>&1 | grep "^result"
  bash tools/quiet.sh env W="$HOME/jdruby/rt20-perfapp-cruby" YJIT=1 OUT="$O/boot-yjit$r" bash "$H" cruby boot 1 2>&1 | grep "^result"
done
