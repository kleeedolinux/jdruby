#!/usr/bin/env bash
# cpx: user instructions per operation for jdruby (tier 2), CRuby+YJIT and CRuby.
#   bash bench/cpx_calls.sh <jdruby binary> [mode ...]      (default: all modes)
# Instruction counts do not depend on box load, so this needs no quiet lane.
B="${1:?binary}"; shift
SLOT="$(cd "$(dirname "$0")/.." && pwd)"; S="$SLOT/bench/cpx_calls.rb"
N="${CPX_N:-2000000}"
MODES="$*"; [ -z "$MODES" ] && MODES="m0 m1 m3 opt kw0 kw kw2 rest blk blk2 iv attr attrw cm super1 super3 new hget hgets hset hfetch aget asize afirst ssize sfrozen seq sdup sinterp sconcat symtos isa resp nil send psend each map heach ary hash splat match start time"
ins() { sudo perf stat -x, -e instructions:u -- "$@" 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}'; }
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
jd() { ins env ${CPX_JDENV:-} "$B" "$S" "$1" "$2"; }
yj() { ins "$HOME/cmp1/ruby/bin/ruby" --yjit --yjit-call-threshold=2 "$S" "$1" "$2"; }
cr() { ins "$HOME/cmp1/ruby/bin/ruby" "$S" "$1" "$2"; }
per() { awk -v a="$1" -v b="$2" -v n="$N" 'BEGIN{printf "%7.1f", (a - b) / n}'; }
jb=$(jd base "$N"); yb=$(yj base "$N"); cb=$(cr base "$N")
printf "%-9s %8s %8s %8s   (instructions per operation above the empty loop; n=%s)\n" mode jdruby yjit cruby "$N"
for m in $MODES; do
  a=$(jd "$m" "$N"); b=$(yj "$m" "$N"); c=$(cr "$m" "$N")
  printf "%-9s %8s %8s %8s\n" "$m" "$(per "$a" "$jb")" "$(per "$b" "$yb")" "$(per "$c" "$cb")"
done
