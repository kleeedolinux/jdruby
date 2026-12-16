#!/usr/bin/env bash
# gcx3: run a command detached-safe with its output in a file and a DONE mark.
#   setsid -f nohup bash bench/gc/gcx3_run.sh <outfile> <command...> > /dev/null 2>&1 < /dev/null
OUT="${1:?outfile}"; shift
"$@" > "$OUT" 2>&1
echo "DONE rc=$?" >> "$OUT"
