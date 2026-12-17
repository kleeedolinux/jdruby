#!/usr/bin/env bash
# cg30: `rails test` wall + max RSS in the gem_rails_app app (W), N rounds,
# jd vs CRuby (IMPL=cruby uses ~/jdruby/ref/bin/ruby). PERF=1: perf record
# the last jd round (JDRUBY_PERFMAP=1) into <out>.perf.
#   bash bench/cg30_rtest.sh <jdruby|cruby> <bin> <out> [rounds] [VAR=val ...]
IMPL="$1"; B="$2"; O="$3"; R="${4:-3}"; shift 4 2>/dev/null || shift $#
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
W="${W:-$HOME/cg30b/railsapp}"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"; export PATH="$BIN:$PATH"
cd "$W/app" || exit 1
RB=jdruby
if [ "$IMPL" = cruby ]; then RB="$B"; export GEM_HOME="$HOME/cmp1/gems" GEM_PATH="$HOME/cmp1/gems"; fi
env "$@" $RB bin/rails test > /dev/null 2>&1
for r in $(seq 1 "$R"); do
  /usr/bin/time -f "wall %e maxrss_kb %M" env "$@" $RB bin/rails test > "$O.r$r" 2>&1
  echo "$IMPL round $r: $(tail -1 "$O.r$r") $(grep -E "runs," "$O.r$r" | tail -1)"
done
if [ "${PERF:-0}" = 1 ]; then
  env JDRUBY_PERFMAP=1 "$@" perf record -F 4000 -g -o "$O.perf" $RB bin/rails test > /dev/null 2>&1
  perf report -i "$O.perf" --no-children --sort symbol --stdio 2>/dev/null | grep -E "^ +[0-9]" | head -40 > "$O.top"
fi
rm -rf "$BIN"
