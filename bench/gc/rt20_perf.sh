#!/usr/bin/env bash
# rt20: perf profile of the Rails server measured window (rt20 binary).
# Usage: bash bench/gc/rt20_perf.sh <tag> [env...]
TAG="${1:-p}"; shift || true
JD="$HOME/jdruby/rt20-bin/jdruby"
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt20-perfapp-jd"
OUT="$HOME/jdruby/rt20-out/$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
export JDRUBY_LIB="${RT20_LIB:-$HOME/jdruby/rt20/lib}:$HOME/jdruby/stdlib-4.0"
env "$@" W="$APP" JD="$JD" PORT=$((20000 + RANDOM % 9000)) OUT="$OUT" PERF="$OUT/perf.data" PERF_OPTS="-F 1999 -g" \
  timeout 400 bash "$H" jd server 20 20 2>&1 | grep -E "^result"
sudo perf report -i "$OUT/perf.data" --no-children --sort sym --stdio -g none --percent-limit 0.3 2>/dev/null | grep -v "^#" | grep -v "^$" | head -45
echo "== callers of the stack scan (children)"
sudo perf report -i "$OUT/perf.data" --children --sort sym --stdio -g none --percent-limit 0.5 2>/dev/null | grep -iE "scan_thread|scan_range|visit_conservative|find|mark_from_roots|fstring|young_mark|collect_young|scan_providers|young_finish|sweep" | head -30
