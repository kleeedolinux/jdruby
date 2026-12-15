#!/usr/bin/env bash
# Run a Ruby script many times (P in parallel) and report the failures.
#   bench/gc/loop.sh <binary> <script> <n> [P]      (env passed through)
# Failing runs keep their stderr in $LOG/fail<i>.err (default /tmp/rt10-loop).
set -u
JD="$1"; S="$2"; N="${3:-20}"; P="${4:-4}"
LOG="${LOG:-/tmp/rt10-loop}"; rm -rf "$LOG"; mkdir -p "$LOG"
export JDRUBY_SEGV_BT=1
cd "$(dirname "$S")"
run() {
  "$JD" "$S" < /dev/null > "$LOG/out$1" 2> "$LOG/err$1"; rc=$?
  if [ $rc -ne 0 ]; then echo "run $1 rc=$rc"; mv "$LOG/err$1" "$LOG/fail$1.err"; fi
  rm -f "$LOG/out$1" "$LOG/err$1"
}
i=0
while [ $i -lt "$N" ]; do
  for j in $(seq "$P"); do i=$((i+1)); [ $i -le "$N" ] && run $i & done
  wait
done
echo "fails=$(ls "$LOG" | grep -c fail)/$N"
