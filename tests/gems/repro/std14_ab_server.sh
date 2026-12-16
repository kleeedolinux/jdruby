#!/usr/bin/env bash
# A/B of the Rails dev server (bench/rails/run.sh, perf1's harness on the box), interleaved.
#   bash tests/gems/repro/std14_ab_server.sh <binA> <binB> [rounds] [warm] [secs]
A="$1"; B="$2"; N="${3:-2}"; WU="${4:-10}"; S="${5:-15}"
L="$HOME/jdruby/std14/lib:$HOME/jdruby/stdlib-4.0"
for i in $(seq 1 "$N"); do
  for b in "$A" "$B"; do
    r=$(cd ~/perf1 && JD="$b" JDRUBY_LIB="$L" timeout 300 bash bench/rails/run.sh jd server "$WU" "$S" 2>&1 | grep -E "^result" | grep -oE "[0-9.]+ req/s|load [0-9.]+$" | tr '\n' ' ')
    echo "round $i $(basename "$(dirname "$(dirname "$b")")")/$(basename "$b"): $r"
  done
done
