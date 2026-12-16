#!/usr/bin/env bash
# rt19: Rails server scoreboard A/B, interleaved rounds (perf1 harness on
# copies of perf1's apps). Usage: rt19_railsbench.sh <jdruby> <lib> <rounds>
JD="$1"; LIB="$2"; R="${3:-3}"
H="$HOME/perf1/bench/rails/run.sh"
for a in jd cruby; do
  [ -d "$HOME/jdruby/rt19-perfapp-$a" ] || cp -r "$HOME/perf1/apps/$a" "$HOME/jdruby/rt19-perfapp-$a"
done
export JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0"
for r in $(seq "$R"); do
  echo "== round $r new (default young sizing)"
  W="$HOME/jdruby/rt19-perfapp-jd" JD="$JD" JDRUBY_GC_STATS=1 OUT="$HOME/jdruby/rt19-out/rb-new$r" bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
  grep -h "JDGC stacks\|JDGC young\|young_collections\|JDGC pauses cpu" "$HOME/jdruby/rt19-out/rb-new$r"/server.log 2>/dev/null | head -4
  echo "== round $r old (JDRUBY_GC_YOUNG_US=300: pause-driven sizing)"
  W="$HOME/jdruby/rt19-perfapp-jd" JD="$JD" JDRUBY_GC_YOUNG_US=300 JDRUBY_GC_STATS=1 OUT="$HOME/jdruby/rt19-out/rb-old$r" bash "$H" jd server 20 20 2>&1 | grep -E "^result|gcstat"
  grep -h "JDGC stacks\|JDGC pauses cpu" "$HOME/jdruby/rt19-out/rb-old$r"/server.log 2>/dev/null | head -4
  echo "== round $r yjit"
  W="$HOME/jdruby/rt19-perfapp-cruby" YJIT=1 OUT="$HOME/jdruby/rt19-out/rb-yjit$r" bash "$H" cruby server 20 20 2>&1 | grep -E "^result|gcstat"
done
