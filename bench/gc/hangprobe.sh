#!/usr/bin/env bash
# Run one unit test N times; on a run that exceeds TL seconds, dump the
# state (R/S), wchan and CPU of every thread, then kill it.
#   bash bench/gc/hangprobe.sh <runs> <test-binary> <test-name> [extra args]
set -u
N="$1"; T="$2"; NAME="$3"; shift 3
TL="${TL:-30}"
ok=0; hang=0; fail=0
for i in $(seq "$N"); do
  if [ "$NAME" = ALL ]; then
    "$T" --test-threads 4 "$@" > /tmp/hp.$$ 2>&1 &
  else
    "$T" --exact "$NAME" --test-threads 1 "$@" > /tmp/hp.$$ 2>&1 &
  fi
  pid=$!
  s=0
  while kill -0 $pid 2>/dev/null && [ $s -lt "$TL" ]; do sleep 1; s=$((s + 1)); done
  if kill -0 $pid 2>/dev/null; then
    hang=$((hang + 1))
    echo "== HANG run $i pid $pid"
    for t in /proc/$pid/task/*; do
      echo "$(basename $t) $(cut -d' ' -f3,14,15 $t/stat) wchan=$(cat $t/wchan 2>/dev/null) $(cat $t/comm)"
    done
    tail -20 /tmp/hp.$$
    kill -KILL $pid
  else
    wait $pid; rc=$?
    if [ $rc -eq 0 ]; then ok=$((ok + 1)); else fail=$((fail + 1)); echo "== FAIL run $i"; tail -8 /tmp/hp.$$; fi
  fi
done
rm -f /tmp/hp.$$
echo "$NAME: ok=$ok fail=$fail hang=$hang of $N"
