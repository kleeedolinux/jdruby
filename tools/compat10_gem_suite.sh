#!/usr/bin/env bash
# compat10 (copy of compat6/compat9 gem_suite.sh): a gem's own test suite under jdruby and
# CRuby 4.0.9 (~/cmp1), side by side.
#   bash tools/compat10_gem_suite.sh <name> <git url> <tag> <minitest|rspec> [glob or spec dir] [extra -I dirs...]
# Clones <url>@<tag> once into ~/jdruby/ext/<name>; each run works on a private copy.
# env: JD (jdruby binary; default $CARGO_TARGET_DIR/release/jdruby), TMO (default 900 s),
# JDHOME (jdruby gem home, default ~/compat9w/gems), GEMLOG (log dir), RREQ (extra -r).
# Prints "<name> cruby rc=..: <summary>" and "<name> jdruby rc=..: <summary>".
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
N=$1; URL=$2; TAG=$3; KIND=$4; GLOB=${5:-}; shift 5 2>/dev/null || shift $#
EXTRA_I=""; for d in "$@"; do EXTRA_I="$EXTRA_I -I$d"; done
JD=${JD:-$CARGO_TARGET_DIR/release/jdruby}
TMO=${TMO:-900}
S=~/jdruby/ext/$N
L=${GEMLOG:-~/compat10w/gemlogs}
mkdir -p "$L"
[ -d "$S" ] || git clone -q --depth 1 --branch "$TAG" "$URL" "$S" || exit 1
case $KIND in
  minitest) [ -n "$GLOB" ] || GLOB="test/**/*_test.rb"
            CODE="Dir[\"$GLOB\"].sort.each { |f| require File.expand_path(f) }" ;;
  rspec)    [ -n "$GLOB" ] || GLOB="spec"
            CODE="require 'rspec/core'; exit RSpec::Core::Runner.run(['$GLOB'])" ;;
esac
run() {
  local who=$1; shift
  W=$(mktemp -d /tmp/compat10_gem_$N.XXXX); cp -a "$S/." "$W/"; cd "$W" || return
  timeout -s KILL "$TMO" "$@" -Ilib -Itest -Ispec $EXTRA_I ${RREQ:-} -e "$CODE" > "$L/$N.$who.log" 2>&1
  local rc=$?
  echo "$N $who rc=$rc: $(grep -aE '[0-9]+ (runs|tests), [0-9]+ assertions|[0-9]+ examples?, [0-9]+ failures?' "$L/$N.$who.log" | tail -1)"
  cd /; rm -rf "$W"
}
GEM_HOME=~/cmp1/gems GEM_PATH=$HOME/cmp1/gems:$HOME/cmp1/ruby/lib/ruby/gems/4.0.0 run cruby ~/cmp1/ruby/bin/ruby ${CRX:-}
GEM_HOME=${JDHOME:-~/compat9w/gems} GEM_PATH=${JDHOME:-$HOME/compat9w/gems}:$HOME/jdruby/stdlib-4.0/gems/4.0.0 JDRUBY_LIB=${ROOT_LIB:-$ROOT/lib}:$HOME/jdruby/stdlib-4.0 run jdruby "$JD"
