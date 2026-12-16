#!/bin/bash
# cg22: Rails boot/console A/B of the lazy-lowering modes on one app
cd ~/jdruby/cg22
export JD=$CARGO_TARGET_DIR/release/jdruby
export W=$HOME/jdruby/cg22-rails PORT=3593
if [ "${MKAPP:-1}" = 1 ]; then
  JDRUBY_LAZY_LOWER=${APPMODE:-1} bash tools/gem_rails_app.sh 2>&1 | grep -E "^measure|FAIL|fails:" | head -12
fi
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
cd $W/app
one() { # mode cap cmd... -> "wall hwm_MB"
  local L=$1 C=$2; shift 2
  local s=$(date +%s.%N)
  local m=$(JDRUBY_LAZY_LOWER=$L JDRUBY_LAZY_WINDOW=$C /usr/bin/time -f "%M" "$@" 2>&1 >/dev/null </dev/null | tail -1)
  local e=$(date +%s.%N)
  echo "$(python3 -c "print(round($e-$s,2))") $((m/1024))"
}
uptime
for r in 1 2 3; do
  for mode in "0 256" "1 256" "1 1024"; do
    b=""; for k in 1 2 3; do b="$b | $(one $mode jdruby bin/rails runner 1)"; done
    echo "r$r mode[$mode] boot (wall MB)$b"
  done
done
for mode in "0 256" "1 256"; do
  set -- $mode
  JDRUBY_LAZY_LOWER=$1 JDRUBY_LAZY_WINDOW=$2 JDRUBY_MEM_STATS=1 jdruby bin/rails runner 1 2>&1 | grep -E "JDMEM (rss|interp)" | cut -c1-600 | sed "s/^/mode[$mode] /"
done
uptime
