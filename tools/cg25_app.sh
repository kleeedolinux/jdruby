#!/usr/bin/env bash
# cg25: tools/gem_rails_app.sh with a cold, then a warm private cache dir.
set -u
S="$HOME/jdruby/cg25"; X="$HOME/jdruby/cg25x"
rm -rf "$X"; mkdir -p "$X/cache"
cd "$S" || exit 4
for k in cold warm; do
  XDG_CACHE_HOME="$X/cache" JD="$CARGO_TARGET_DIR/release/jdruby" W="$X/w" PORT=$((4500 + RANDOM % 400)) LOAD_SECS=10 bash tools/gem_rails_app.sh > "$X/$k.log" 2>&1
  echo "$k rc=$? $(grep -E 'fails:' "$X/$k.log" | tail -1)"; grep FAIL "$X/$k.log" | head -5
  rm -rf "$X/w"
done
