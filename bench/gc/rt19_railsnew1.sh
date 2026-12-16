#!/usr/bin/env bash
# rt19: one `rails new` with binary $1 (extra env after it); prints the tail
JD="$1"; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
W="$HOME/jdruby/rt19-rn"; rm -rf "$W"; mkdir -p "$W"
( cd "$W" && env JDRUBY_SEGV_BT=1 "$@" timeout 300 jdruby "$GEM_HOME/bin/rails" new app --skip-bundle --skip-git --skip-system-test ) > "$W.log" 2>&1 < /dev/null
echo "rc=$?"
grep -v "^\s*create\|^\s*$" "$W.log" | tail -40
rm -rf "$W" "$BIN"
