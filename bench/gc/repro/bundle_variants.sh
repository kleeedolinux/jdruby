#!/usr/bin/env bash
# Run `bundle install` of an existing rails-new app under GC variants.
#   bash bench/gc/repro/bundle_variants.sh <binary> <app-dir> <runs> VAR=val [VAR=val ...]
# (each argument after <runs> is one variant; X=1 is the default build)
J="$1"; APP="$2"; N="$3"; shift 3
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
B=$(mktemp -d); ln -sf "$J" "$B/jdruby"; export PATH="$B:$PATH"
cd "$APP" || exit 1
for e in "$@"; do
  r=""
  for i in $(seq "$N"); do
    rm -f Gemfile.lock  # resolve (and fetch metadata) every time
    t0=$(date +%s)
    env $e timeout 600 jdruby "$GEM_HOME/bin/bundle" install > "$B/log" 2>&1
    rc=$?
    r="$r $rc/$(( $(date +%s) - t0 ))s"
    [ $rc -ne 0 ] && [ -n "${KEEP:-}" ] && { grep -av warning "$B/log" | grep -a -A60 -m1 "JDGC"; tail -40 "$B/log"; } > "$KEEP.$e.$i.log"
  done
  echo "$e:$r"
done
rm -rf "$B"
