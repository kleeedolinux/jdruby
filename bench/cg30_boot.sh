#!/usr/bin/env bash
# cg30: Rails boot memory: `rails runner` (boot, then exit) with
# JDRUBY_MEM_STATS + max RSS, N rounds; warm caches (one unmeasured run first).
#   bash bench/cg30_boot.sh <jdruby> <out> [rounds] [VAR=val ...]
B="$1"; O="$2"; R="${3:-3}"; shift 3 2>/dev/null || shift $#
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
A="$HOME/cg30sb/app-jd"
[ -d "$A" ] || { mkdir -p "$HOME/cg30sb"; cp -r ~/perf1/apps/jd "$A"; }
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
cd "$A/app" || exit 1
env "$@" jdruby bin/rails runner 'nil' > /dev/null 2>&1
for r in $(seq 1 "$R"); do
  /usr/bin/time -f "maxrss_kb %M wall %e" env JDRUBY_MEM_STATS=1 "$@" jdruby bin/rails runner 'nil' > "$O.r$r" 2>&1
  echo "round $r: $(grep -E "maxrss_kb" "$O.r$r") | $(grep -hE "JDMEM heaps" "$O.r$r" | cut -c1-200)"
done
rm -rf "$BIN"
