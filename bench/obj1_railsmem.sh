#!/usr/bin/env bash
# obj1: Rails boot (bin/rails runner 1) peak RSS + JDRUBY_MEM_STATS for binaries.
#   bash bench/obj1_railsmem.sh <bin>...   (app from obj1_verify.sh: ~/jdruby/obj1-rails/app)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${APP:-$HOME/jdruby/obj1-rails/app}"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
uptime
for r in 1 2 3; do
  for b in "$@"; do
    BIN="$(mktemp -d)"; ln -sf "$b" "$BIN/jdruby"
    ( cd "$APP" && PATH="$BIN:$PATH" /usr/bin/time -o /tmp/obj1_rm.time -f "%M %e" jdruby bin/rails runner 1 > /dev/null 2>/tmp/obj1_rm.err )
    o=$(tail -1 /tmp/obj1_rm.time)
    echo "$(basename $b) run $r: $(( ${o% *} / 1024 )) MB ${o#* } s"
  done
done
for b in "$@"; do
  BIN="$(mktemp -d)"; ln -sf "$b" "$BIN/jdruby"
  echo "== MEM_STATS $(basename $b)"
  ( cd "$APP" && PATH="$BIN:$PATH" JDRUBY_MEM_STATS=1 jdruby bin/rails runner 1 2>&1 >/dev/null | tail -40 )
done
uptime
