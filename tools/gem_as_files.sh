#!/usr/bin/env bash
# Run some activesupport (or other component) test files once, printing each summary line.
#   bash tools/gem_as_files.sh <component> <file>...     (box; env JD, TMO per file)
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
C="$1"; shift
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export BUNDLE_GEMFILE="$ROOT/tests/gems/rails_suite/Gemfile" JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
export RAILS_SRC="$HOME/jdruby/ext/rails" PARALLEL_WORKERS=1 NO_FORK=1
cd "$RAILS_SRC/$C" || exit 2
for f in "$@"; do
  s=$(timeout -k 5 "${TMO:-300}" "$JD" -Ilib -Itest "$f" 2>&1 < /dev/null | grep -a "runs, " | tail -1)
  echo "$f ${s:-NO SUMMARY (rc=$?)}"
done
