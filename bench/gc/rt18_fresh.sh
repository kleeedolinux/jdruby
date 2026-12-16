#!/usr/bin/env bash
# rt18: fresh `rails new` + `bundle install` loop (the intermittent SIGSEGV).
#   bash bench/gc/rt18_fresh.sh <tag> <n> [env...]
# Logs of failing runs: ~/jdruby/rt18-loop/<tag>/run<i>.log
set -u
TAG="$1"; N="$2"; shift 2
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JD="${JD:-$CARGO_TARGET_DIR/release/jdruby}"
OUT="$HOME/jdruby/rt18-loop/$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
W="$HOME/jdruby/rt18-fresh-$TAG"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="${RT_LIB:-$ROOT/lib}:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
bad=0
for i in $(seq "$N"); do
  rm -rf "$W"; mkdir -p "$W"
  ( cd "$W" && timeout 300 jdruby "$GEM_HOME/bin/rails" new app --skip-bundle --skip-git --skip-system-test ) > "$OUT/new$i.log" 2>&1 < /dev/null
  ( cd "$W/app" && env JDRUBY_SEGV_BT=1 "$@" timeout 600 jdruby "$GEM_HOME/bin/bundle" install ) > "$OUT/run$i.log" 2>&1 < /dev/null
  rc=$?
  if [ $rc -ne 0 ]; then bad=$((bad+1)); echo "run $i rc=$rc"; else rm -f "$OUT/run$i.log" "$OUT/new$i.log"; fi
done
rm -rf "$W"
echo "$TAG: $bad bad of $N (load $(cut -d' ' -f1-3 /proc/loadavg))"
