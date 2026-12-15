#!/usr/bin/env bash
# Differential stdlib tests: tests/stdlib/*.rb under the reference vs jdruby.
#   tools/stdlib_test.sh [jdruby] [conform.py args...]
# (conform.py needs an absolute --dir: it runs each file with cwd = its dir.)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
JD="${1:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"; shift || true
exec python3 "$ROOT/tools/conform.py" --dir "$ROOT/tests/stdlib" --impl "$JD" "$@"
