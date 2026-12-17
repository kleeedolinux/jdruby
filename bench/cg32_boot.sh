#!/usr/bin/env bash
# cg31: Rails boot memory (`rails runner nil`, warm caches) with
# JDRUBY_MEM_STATS + JDRUBY_MI_STATS + max RSS, N rounds.
#   bash bench/cg31_boot.sh <jdruby> <out> [rounds] [VAR=val ...]
B="$1"; O="$2"; R="${3:-3}"; shift 3 2>/dev/null || shift $#
SLOT="${SLOT:-$(cd "$(dirname "$0")/.." && pwd)}"
A="$HOME/cg32b/app-jd"
[ -d "$A" ] || { mkdir -p "$HOME/cg32b"; cp -r ~/perf1/apps/jd "$A"; }
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
cd "$A/app" || exit 1
timeout 300 env "$@" jdruby bin/rails runner 'nil' > /dev/null 2>&1
for r in $(seq 1 "$R"); do
  timeout 300 /usr/bin/time -f "maxrss_kb %M wall %e" env JDRUBY_MEM_STATS=1 JDRUBY_MI_STATS=1 "$@" jdruby bin/rails runner 'nil' > "$O.r$r" 2>&1
  echo "round $r: $(grep -E "maxrss_kb" "$O.r$r") | $(grep -hE "JDMI after_collect total|JDMI before_collect total" "$O.r$r" | tr '\n' ' ')"
done
rm -rf "$BIN"
