#!/usr/bin/env bash
# rt19: perf profile of one Rails server window with binary $1 (lib $2);
# prints the top GC symbols (self).
JD="$1"; LIB="$2"
export JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0"
P="$HOME/jdruby/rt19-out/rt19.perf.data"
W="$HOME/jdruby/rt19-perfapp-jd" JD="$JD" PERF="$P" PERF_OPTS="-F 999" OUT="$HOME/jdruby/rt19-out/rb-perf" bash "$HOME/perf1/bench/rails/run.sh" jd server 20 20 2>&1 | grep -E "^result"
sudo perf report -i "$P" --no-children --sort sym --stdio -g none --percent-limit 0.4 2>/dev/null | grep -v "^#" | grep -v "^$" | head -40
sudo rm -f "$P" "$P.old"
