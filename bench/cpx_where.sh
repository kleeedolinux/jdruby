#!/usr/bin/env bash
# cpx: where the user instructions of one cpx_calls.rb mode go (jdruby), by symbol,
# in instructions per operation. Sampling on instructions:u: load independent.
#   bash bench/cpx_where.sh <jdruby binary> <mode> [top]
B="${1:?binary}"; M="${2:?mode}"; TOP="${3:-25}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"; S="$SLOT/bench/cpx_calls.rb"; N="${CPX_N:-2000000}"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
D=$(mktemp -d /tmp/cpx_where.XXXXXX)
E="${CPX_JDENV:-JDRUBY_JIT_CALLS=50 JDRUBY_JIT_LOOPS=500 JDRUBY_JIT_SYNC=1}"
sudo perf record -q -e instructions:u -c 20011 -o "$D/p.data" -- env $E JDRUBY_PERFMAP=1 "$B" "$S" "$M" "$N" >/dev/null 2>&1
T=$(sudo perf stat -x, -e instructions:u -- env $E "$B" "$S" "$M" "$N" 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}')
T0=$(sudo perf stat -x, -e instructions:u -- env $E "$B" "$S" base "$N" 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}')
echo "mode $M: $(awk -v a="$T" -v b="$T0" -v n="$N" 'BEGIN{printf "%.1f", (a - b) / n}') instructions/op above the empty loop ($(awk -v a="$T" -v n="$N" 'BEGIN{printf "%.1f", a / n}') total/op incl. startup and loop)"
sudo perf report -f -i "$D/p.data" --no-children --sort sym --stdio -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -"$TOP" \
  | awk -v t="$T" -v n="$N" '{p=$1; sub(/%/, "", p); $1=""; printf "%8.1f  %s\n", p / 100 * t / n, $0}'
sudo rm -rf "$D"
