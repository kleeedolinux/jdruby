#!/usr/bin/env bash
# Install a gem into a private test home and diff a smoke script, jdruby vs reference.
#   tools/gemtest.sh <gem> [version]           (runs on the box)
# env: JD (jdruby binary, default $CARGO_TARGET_DIR/release/jdruby), JOPT (default -O0),
#      SMOKE (script, default tests/gems/<gem>.rb), NOINSTALL=1 (skip install),
#      GT (test root, default ~/jdruby/gems-test), TMO (seconds per step, default 900).
# Home:  $GT/home, shared: jdruby installs (from rubygems.org); the reference build has no
#        openssl and no psych, so it cannot `gem install` at all: it uses the same installed
#        files and builds native extensions itself into extensions/x86_64-linux/... next to
#        jdruby's extensions/<cpu>-jdruby/... (tests/gems/ref_build_ext.rb). Nothing system-wide.
# Logs:  $GT/logs/<gem>.{jd,ref}.{install,smoke}.log ; summary line on stdout.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
G="${1:?usage: tools/gemtest.sh <gem> [version]}"; V="${2:-}"
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
REF="${REF:-$HOME/jdruby/ref/bin/ruby}"
JOPT="${JOPT:--O0}"
GT="${GT:-$HOME/jdruby/gems-test}"
TMO="${TMO:-900}"
SMOKE="${SMOKE:-$ROOT/tests/gems/$G.rb}"
mkdir -p "$GT/home" "$GT/logs" "$GT/spec-cache"
export GEM_SPEC_CACHE="$GT/spec-cache" GEMRC=/dev/null
# jdruby's built-in load path points at the checkout it was built from (~/jdruby/<slot>,
# which every tools/box.sh call deletes and re-extracts): use this checkout's lib/ and the
# stdlib copy explicitly, so runs never see a half-extracted tree.
STDLIB="${STDLIB:-$HOME/jdruby/stdlib-4.0}"
export JDRUBY_LIB="$ROOT/lib:$STDLIB${JDRUBY_LIB:+:$JDRUBY_LIB}"
VER=(); [ -n "$V" ] && VER=(-v "$V")

run() { # <jd|ref> <step> cmd...
  local who="$1" step="$2"; shift 2
  local home="$GT/home"
  local log="$GT/logs/$G.$who.$step.log" t0 t1 rc
  t0=$(date +%s.%N)
  ( cd "${RUNDIR:-$GT}" && GEM_HOME="$home" GEM_PATH="$home" timeout "$TMO" "$@" ) > "$log" 2>&1
  rc=$?
  t1=$(date +%s.%N)
  printf '%s:%s rc=%d %.1fs\n' "$who" "$step" "$rc" "$(echo "$t1 - $t0" | bc)" >> "$GT/logs/$G.times"
  echo "$rc $(printf '%.1f' "$(echo "$t1 - $t0" | bc)")"
}

: > "$GT/logs/$G.times"
if [ -z "${NOINSTALL:-}" ]; then
  # ext sources are shared with the reference's build: no stale objects into jdruby's
  find "$GT/home/gems" -maxdepth 1 -name "$G-[0-9]*" -exec find {}/ext -name '*.o' -delete \; 2>/dev/null
  JI=$(run jd install "$JD" $JOPT "$ROOT/tests/gems/gem.rb" install --no-document "${VER[@]}" "$G")
  # RUBYLIB=refshim also reaches the reference's extconf.rb children (mini_portile2 wants yaml)
  RI=$(run ref install env RUBYLIB="$ROOT/tests/gems/refshim" "$REF" "$ROOT/tests/gems/ref_build_ext.rb")
else
  JI="- -"; RI="- -"
fi
SM="no-smoke"
if [ -f "$SMOKE" ]; then
  JS=$(run jd smoke "$JD" $JOPT -rrubygems "$SMOKE")
  # refshim: stand-ins for the reference's missing psych/openssl (see the files there)
  RS=$(run ref smoke "$REF" -I"$ROOT/tests/gems/refshim" -rrubygems "$SMOKE")
  # the reference warns about gems whose extensions only jdruby built: not a difference
  if diff <(grep -v "^Ignoring .* because its extensions are not built" "$GT/logs/$G.ref.smoke.log") "$GT/logs/$G.jd.smoke.log" > "$GT/logs/$G.diff"; then
    SM="smoke=MATCH"
  else
    SM="smoke=DIFF($(wc -l < "$GT/logs/$G.diff") lines)"
  fi
  SM="$SM jd[rc,s]=$JS ref[rc,s]=$RS"
fi
echo "$G ${V:-latest}: install jd[rc,s]=$JI ref[rc,s]=$RI $SM"
