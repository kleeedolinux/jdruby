#!/usr/bin/env bash
# compat8: kill process trees rooted at the given PIDs (children first).
kt() { local c; for c in $(pgrep -P "$1"); do kt "$c"; done; kill -${SIG:-TERM} "$1" 2>/dev/null; }
for p in "$@"; do kt "$p"; done
echo "killed $*"
