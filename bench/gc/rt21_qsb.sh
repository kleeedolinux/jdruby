#!/usr/bin/env bash
# rt21: Rails scoreboard in the quiet lane, interleaved jd / CRuby / CRuby+YJIT,
# server 20+20 s, then boot x rounds. Each run goes through tools/quiet.sh.
#   bash bench/gc/rt21_qsb.sh <bindir-with-jdruby> <rounds> <outdir>
BD="${1:?bindir}"; R="${2:-3}"; O="${3:-$HOME/jdruby/rt21-qsb}"; mkdir -p "$O"
D="$(cd "$(dirname "$0")/../.." && pwd)"
H="$HOME/perf1/bench/rails/run.sh"
LIB="$D/lib:$HOME/jdruby/stdlib-4.0"
Q="bash $D/tools/quiet.sh"
fresh() { rm -rf "$1"; cp -r "$2" "$1"; rm -f "$1"/app/tmp/pids/*.pid; }
for r in $(seq "$R"); do
  fresh "$HOME/jdruby/rt21-qsb-jd" "$HOME/perf1/apps/jd"
  echo "== round $r jd (load $(cut -d' ' -f1-3 /proc/loadavg))"
  $Q env W="$HOME/jdruby/rt21-qsb-jd" JD="$BD/jdruby" JDRUBY_LIB="$LIB" JDRUBY_GC_STATS=1 \
    PORT=$((20000 + RANDOM % 9000)) OUT="$O/jd-$r" bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
  grep -h "JDGC pauses young\|JDGC pauses all" "$O/jd-$r/server.log"
  for y in 0 1; do
    fresh "$HOME/jdruby/rt21-qsb-cr" "$HOME/perf1/apps/cruby"
    echo "== round $r cruby yjit=$y (load $(cut -d' ' -f1-3 /proc/loadavg))"
    if [ $y = 1 ]; then
      $Q env W="$HOME/jdruby/rt21-qsb-cr" YJIT=1 PORT=$((30000 + RANDOM % 9000)) OUT="$O/yjit-$r" bash "$H" cruby server 20 20 2>&1 | grep -E "^result|gcstat"
    else
      $Q env W="$HOME/jdruby/rt21-qsb-cr" PORT=$((30000 + RANDOM % 9000)) OUT="$O/cruby-$r" bash "$H" cruby server 20 20 2>&1 | grep -E "^result|gcstat"
    fi
  done
done
for r in $(seq "$R"); do
  fresh "$HOME/jdruby/rt21-qsb-jd" "$HOME/perf1/apps/jd"
  $Q env W="$HOME/jdruby/rt21-qsb-jd" JD="$BD/jdruby" JDRUBY_LIB="$LIB" OUT="$O/boot-jd$r" bash "$H" jd boot 1 2>&1 | grep "^result"
  fresh "$HOME/jdruby/rt21-qsb-cr" "$HOME/perf1/apps/cruby"
  $Q env W="$HOME/jdruby/rt21-qsb-cr" YJIT=1 OUT="$O/boot-yjit$r" bash "$H" cruby boot 1 2>&1 | grep "^result"
done
rm -rf "$HOME/jdruby/rt21-qsb-jd" "$HOME/jdruby/rt21-qsb-cr"
