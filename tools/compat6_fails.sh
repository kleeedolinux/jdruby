#!/usr/bin/env bash
# compat6: print minitest failures/errors (first N lines each) of a log.  bash tools/compat6_fails.sh <log> [lines]
awk -v N=${2:-12} '/^  [0-9]+\) (Failure|Error):/{c=N} c>0{print; c--}' "$1" | head -${3:-200}
grep -a -v "warning:" "$1" | tail -${TAILN:-0}
