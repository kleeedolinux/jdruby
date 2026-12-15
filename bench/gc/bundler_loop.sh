#!/usr/bin/env bash
# Loop Bundler resolution in a `rails new` app to reproduce GC heap confusion.
#   bench/gc/bundler_loop.sh <binary> <n> [app-dir]     (env passed through, e.g. JDRUBY_GC_VERIFY=1)
# App: created once with tools/gem_rails_new.sh minimal (W=~/jdruby/railsnew-rt10).
# Prints one line per run: "run <i> rc=<rc>" and the first error line on failure.
set -u
JD="$1"; N="${2:-10}"; APP="${3:-$HOME/jdruby/railsnew-rt10/demo-minimal}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" JDRUBY_SEGV_BT=1
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
LOG="${LOG:-/tmp/rt10-bundler}"; mkdir -p "$LOG"
fails=0
for i in $(seq "$N"); do
  ( cd "$APP" && rm -f Gemfile.lock && timeout 600 jdruby "$GEM_HOME/bin/bundle" ${BCMD:-lock} ) > "$LOG/run$i.log" 2>&1 < /dev/null
  rc=$?
  if [ $rc -ne 0 ]; then
    fails=$((fails+1)); echo "run $i rc=$rc"
    grep -aE "signal|SEGV|Error|error|find_method|JDGC" "$LOG/run$i.log" | head -6 | sed 's/^/  /'
  else
    echo "run $i rc=0"; rm -f "$LOG/run$i.log"
  fi
done
echo "fails=$fails/$N"
rm -rf "$BIN"
