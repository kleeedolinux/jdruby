#!/usr/bin/env bash
# Creates the Rails benchmark app once per implementation (runs on the box).
#   bash bench/rails/setup.sh jd|cruby [W]
# W default ~/perf1/apps/<impl>; the app is $W/app, the load client $W/logs/load.rb.
# Uses tools/gem_rails_app.sh unchanged (same app, same load client as the cmp1 numbers).
# env JD: jdruby binary (default ~/jdruby/target-main/release/jdruby).
set -u
IMPL="${1:?jd|cruby}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
W="${2:-$HOME/perf1/apps/$IMPL}"
C="$HOME/cmp1"
case "$IMPL" in
  jd) export JD="${JD:-$HOME/jdruby/target-main/release/jdruby}" GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" ;;
  cruby)
    mkdir -p "$HOME/perf1/wrap"
    printf '#!/bin/sh\nexport PATH=%s/ruby/bin:$PATH\nexec %s/ruby/bin/ruby $RUBYOPT_EXTRA "$@"\n' "$C" "$C" > "$HOME/perf1/wrap/cruby"
    chmod +x "$HOME/perf1/wrap/cruby"
    export JD="$HOME/perf1/wrap/cruby" GEM_HOME="$C/gems" GEM_PATH="$C/gems" ;;
  *) echo "impl: jd|cruby"; exit 2 ;;
esac
W="$W" LOAD_SECS="${LOAD_SECS:-5}" PORT="${PORT:-3590}" bash "$ROOT/tools/gem_rails_app.sh"
