#!/usr/bin/env bash
# rt19: wait (max $2 s) until ~/jdruby/rt19-out/<tag>.sum exists or a failing
# log contains a verifier/hash-check message; print status.
TAG="$1"; MAX="${2:-1500}"; t=0
while [ $t -lt "$MAX" ]; do
  [ -f "$HOME/jdruby/rt19-out/$TAG.sum" ] && break
  if [ -n "${3:-}" ] && grep -l -s "JDGC verify\|HASH_CHECK" "$HOME"/jdruby/rt18-loop/"$TAG"-*/run*.log >/dev/null; then break; fi
  sleep 10; t=$((t+10))
done
cat "$HOME/jdruby/rt19-out/$TAG".sum "$HOME/jdruby/rt19-out/$TAG"-*.txt 2>/dev/null
grep -l -s "JDGC verify\|HASH_CHECK" "$HOME"/jdruby/rt18-loop/"$TAG"-*/run*.log
cat /proc/loadavg
