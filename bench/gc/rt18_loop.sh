#!/usr/bin/env bash
# rt18 crash loop: run a command in the rails app N times with extra env,
# keep logs of failing runs.
#   bash bench/gc/rt18_loop.sh <tag> <n> <env...> -- <cmd...>
set -u
TAG="$1"; N="$2"; shift 2
ENVS=()
while [ "$1" != "--" ]; do ENVS+=("$1"); shift; done; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JD="${JD:-$CARGO_TARGET_DIR/release/jdruby}"
APP="${APP:-$HOME/jdruby/rt18-rails/app}"
OUT="$HOME/jdruby/rt18-loop/$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
bad=0
for i in $(seq "$N"); do
  [ -n "${PRE:-}" ] && ( cd "$APP" && eval "$PRE" )
  ( cd "$APP" && env JDRUBY_SEGV_BT=1 "${ENVS[@]}" timeout 600 "$@" ) > "$OUT/run$i.log" 2>&1 < /dev/null
  rc=$?
  if [ $rc -ne 0 ]; then bad=$((bad+1)); echo "run $i rc=$rc"; else rm -f "$OUT/run$i.log"; fi
done
echo "$TAG: $bad bad of $N (load $(cut -d' ' -f1-3 /proc/loadavg))"
