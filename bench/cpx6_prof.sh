#!/usr/bin/env bash
# cpx4 copy of cpx3_prof.sh: profiled fixed load (instructions:u, call graphs) + the cpx_incl.py tables.
#   bash bench/cpx4_prof.sh <tag> <binary> [VAR=val ...]   -> ~/cpx6w/prof-<tag>/{fx.txt,self.txt,work.txt,entry.txt,alloc.txt}
TAG="${1:?tag}"; B="${2:?bin}"; shift 2
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
O="$HOME/cpx6w/prof-$TAG"; rm -rf "$O"; mkdir -p "$O"
CPX_PERF=1 bash "$SLOT/bench/cpx6_fixed.sh" "c6$TAG" jd "$B" JDRUBY_JIT_SYNC=1 JDRUBY_PERFMAP=1 "$@" > "$O/fx.txt" 2>&1
P="$HOME/cpxw/fx/c6$TAG/perf.data"
perf script -f -i "$P" -F comm,tid,ip,sym,dso 2>/dev/null > "$O/script.txt"
for m in self work entry alloc; do
  python3 "$SLOT/bench/cpx_incl.py" "${CPX_COMM:-.}" "$m" "${TOP:-70}" < "$O/script.txt" > "$O/$m.txt" 2>&1
done
echo "samples $(grep -c '^[^ 	]' "$O/script.txt")" >> "$O/fx.txt"
rm -f "$O/script.txt.gz"; gzip -f "$O/script.txt"
echo done >> "$O/fx.txt"
