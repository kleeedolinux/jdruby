#!/usr/bin/env bash
# Run a Rails component's own test suite file by file under jdruby (runs on the box).
#   tools/gem_rails_suite.sh <component> [file-glob]     e.g. activesupport 'test/core_ext/*_test.rb'
# env: JD (binary), RAILS_SRC (default ~/jdruby/ext/rails, cloned at the installed tag),
#      TMO (seconds per file, default 300), OUT (default ~/jdruby/rails-suite/<component>).
# Per file: $OUT/logs/<file>.log ; summary lines "<file> rc=<rc> <runs> <assertions> <failures>
# <errors> <skips>" in $OUT/summary.txt ; totals on stdout at the end.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
C="${1:?usage: tools/gem_rails_suite.sh <component> [glob]}"; GLOB="${2:-test/**/*_test.rb}"
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
RAILS_SRC="${RAILS_SRC:-$HOME/jdruby/ext/rails}"
TMO="${TMO:-300}"
OUT="${OUT:-$HOME/jdruby/rails-suite/$C}"
export RAILS_SRC GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile" JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
export PARALLEL_WORKERS=1 NO_FORK=1
# tests spawn `bin/rails` (#!/usr/bin/env jdruby) and `bundle` (railties generators)
# (gem binstubs in the shared home carry the shebang of whichever slot installed them, often
# deleted since: wrap the ones the tests call)
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"
# railties tests run `exe/rails` (#!/usr/bin/env ruby) as upstream does under the Ruby being
# tested; on the box `ruby` is the system Ruby 3.2 (compat1: app_generator "inside existing
# rails directory" got empty output from it)
ln -sf "$JD" "$BIN/ruby"
for b in bundle rails rake; do
  printf '#!/bin/sh\nexec "%s" "%s/bin/%s" "$@"\n' "$JD" "$GEM_HOME" "$b" > "$BIN/$b"; chmod +x "$BIN/$b"
done
export PATH="$BIN:$GEM_HOME/bin:$PATH"
mkdir -p "$OUT/logs"; : > "$OUT/summary.txt"
cd "$RAILS_SRC/$C" || exit 2
shopt -s globstar nullglob
for f in $GLOB; do
  log="$OUT/logs/${f//\//_}.log"
  timeout -k 5 "$TMO" "$JD" -Ilib -Itest "$f" > "$log" 2>&1 < /dev/null
  rc=$?
  s=$(grep -aE '^[0-9]+ runs, [0-9]+ assertions' "$log" | tail -1)
  read -r r a fl e sk <<< "$(echo "$s" | sed -E 's/([0-9]+) runs, ([0-9]+) assertions, ([0-9]+) failures, ([0-9]+) errors, ([0-9]+) skips.*/\1 \2 \3 \4 \5/')"
  [ -z "$s" ] && { r=-; a=-; fl=-; e=-; sk=-; }
  echo "$f rc=$rc $r $a $fl $e $sk" >> "$OUT/summary.txt"
done
awk '{n++; if($3=="-"){crash++; if($2=="rc=124")to++} else {r+=$3;a+=$4;f+=$5;e+=$6;s+=$7}}
  END{printf "files %d (no summary %d, of which timeout %d) runs %d assertions %d failures %d errors %d skips %d\n",n,crash,to,r,a,f,e,s}' "$OUT/summary.txt"
