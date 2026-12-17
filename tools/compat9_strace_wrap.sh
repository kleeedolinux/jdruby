#!/usr/bin/env bash
# compat9: run jdruby ($JD) under strace -f, trace in /tmp/compat9_strace.<pid>
exec strace -f -tt -s 120 -o /tmp/compat9_strace.$$ "$JD" "$@"
