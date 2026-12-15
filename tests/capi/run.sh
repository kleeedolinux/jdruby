#!/usr/bin/env bash
# Differential C-API tests: every tests/capi/<name>/ holds <name>.c (with
# Init_<name>) and test.rb. The extension is built twice -- with CRuby's
# own headers (extconf.rb + make, run by the reference ruby) and with
# JDRuby's (tools/build_ext.sh) -- and test.rb's output under both
# interpreters must be identical.
#   tests/capi/run.sh [jdruby-binary] [name...]
# Env: REF (reference ruby), JDRUBY_GC_STRESS passed through to jdruby.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JD="${1:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
shift || true
REF="${REF:-$HOME/jdruby/ref/bin/ruby}"
OUT="${CAPI_OUT:-/tmp/capi-$USER}"
mkdir -p "$OUT"
names=("$@")
if [ ${#names[@]} -eq 0 ]; then
  for d in "$ROOT"/tests/capi/*/; do names+=("$(basename "$d")"); done
fi
pass=0; fail=0; failed=()
for n in "${names[@]}"; do
  src="$ROOT/tests/capi/$n"
  [ -f "$src/$n.c" ] || continue
  r="$OUT/$n/ref"; j="$OUT/$n/jd"
  rm -rf "$OUT/$n"; mkdir -p "$r" "$j"
  cp "$src"/*.c "$src"/*.h "$r"/ 2>/dev/null
  printf 'require "mkmf"\n$CFLAGS << " -Wno-unused-function"\ncreate_makefile("%s")\n' "$n" > "$r/extconf.rb"
  if ! (cd "$r" && "$REF" extconf.rb >/dev/null && make -s >/dev/null 2>"$r/make.err"); then
    echo "FAIL $n (reference build)"; cat "$r/make.err" | head -20; fail=$((fail+1)); failed+=("$n"); continue
  fi
  if ! "$ROOT/tools/build_ext.sh" "$src" -o "$j/$n.so" 2>"$j/build.err"; then
    echo "FAIL $n (jdruby build)"; head -30 "$j/build.err"; fail=$((fail+1)); failed+=("$n"); continue
  fi
  (cd "$src" && timeout 60 "$REF" -I "$r" test.rb >"$r/out.txt" 2>&1)
  (cd "$src" && timeout 120 "$JD" -I "$j" test.rb >"$j/out.txt" 2>&1)
  if diff -u "$r/out.txt" "$j/out.txt" >"$OUT/$n/diff.txt"; then
    echo "ok   $n ($(wc -l <"$r/out.txt") lines)"; pass=$((pass+1))
  else
    echo "FAIL $n"; head -40 "$OUT/$n/diff.txt"; fail=$((fail+1)); failed+=("$n")
  fi
done
echo "capi: $pass passed, $fail failed ${failed[*]:-}"
[ $fail -eq 0 ]
