#!/usr/bin/env bash
# crash1: tools/boxsh_noext.sh with retries when ssh cannot connect (the box
# was dropping connections under load). Usage: bash tools/crash1_box.sh '<cmd>'
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
for i in 1 2 3 4 5 6 7 8; do
  out="$(bash "$ROOT/tools/boxsh_noext.sh" crash1 "$1" 2>&1)"
  rc=$?
  case "$out" in
    *"ssh: connect to host"*"Connection timed out"*) sleep 20 ;;
    *) printf '%s\n' "$out"; exit $rc ;;
  esac
done
echo "crash1_box: ssh kept failing"; exit 255
