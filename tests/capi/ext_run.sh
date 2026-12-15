#!/usr/bin/env bash
# Real C extensions: build unmodified sources with our headers, then run a
# smoke script under the reference ruby (its own copy of the extension) and
# under jdruby (ours) and compare.
#   tests/capi/ext_run.sh [jdruby-binary] [ext...]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JD="${1:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
shift || true
REF="${REF:-$HOME/jdruby/ref/bin/ruby}"
SRC="$HOME/jdruby/ref/src/ruby-4.0.9/ext"
GEMS="$HOME/jdruby/ref/ruby-4.0/lib/ruby/gems/4.0.0/gems"
O="${CAPI_EXT_OUT:-/tmp/capi-ext-out}"
T="$ROOT/tests/capi/ext"
EXT="$HOME/jdruby/ext"
mkdir -p "$O"
exts=("$@")
[ ${#exts[@]} -gt 0 ] || exts=(racc strscan json date bigdecimal msgpack bcrypt)
pass=0; fail=0
for e in "${exts[@]}"; do
  inc=(); refinc=()
  case "$e" in
    racc)
      bash "$ROOT/tests/capi/ext.sh" "$GEMS/racc-1.8.1/ext/racc/cparse" "$O/racc/cparse.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      "$REF" -I "$GEMS/racc-1.8.1/lib" "$GEMS/racc-1.8.1/bin/racc" "$T/calc.y" -o "$O/calc_parser.rb" >/dev/null
      cp "$T/racc_smoke.rb" "$O/racc_smoke.rb"
      script="$O/racc_smoke.rb"; inc=(-I "$GEMS/racc-1.8.1/lib") ;;
    strscan)
      bash "$ROOT/tests/capi/ext.sh" "$SRC/strscan" "$O/strscan.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/strscan_smoke.rb" ;;
    json)
      { bash "$ROOT/tests/capi/ext.sh" "$SRC/json/parser" "$O/json/ext/parser.so" &&
        bash "$ROOT/tests/capi/ext.sh" "$SRC/json/generator" "$O/json/ext/generator.so"; } >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/json_smoke.rb"; inc=(-I "$SRC/json/lib") ;;
    date)
      bash "$ROOT/tests/capi/ext.sh" "$SRC/date" "$O/date_core.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/date_smoke.rb"; inc=(-I "$SRC/date/lib") ;;
    bigdecimal)
      bash "$ROOT/tests/capi/ext.sh" "$GEMS/bigdecimal-4.0.1/ext/bigdecimal" "$O/bigdecimal.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/bigdecimal_smoke.rb"; inc=(-I "$GEMS/bigdecimal-4.0.1/lib") ;;
    msgpack)
      bash "$ROOT/tests/capi/ext.sh" "$EXT/msgpack-1.8.0/ext/msgpack" "$O/msgpack/msgpack.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/msgpack_smoke.rb"; inc=(-I "$EXT/msgpack-1.8.0/lib"); refinc=(-I "$O/ref-msgpack"); refsrc="$EXT/msgpack-1.8.0/ext/msgpack" ;;
    bcrypt)
      bash "$ROOT/tests/capi/ext.sh" "$EXT/bcrypt-3.1.20/ext/mri" "$O/bcrypt_ext.so" >"$O/$e.build" 2>&1 || { echo "FAIL $e (build)"; tail -5 "$O/$e.build"; fail=$((fail+1)); continue; }
      script="$T/bcrypt_smoke.rb"; inc=(-I "$EXT/bcrypt-3.1.20/lib" -I "$T/stub"); refinc=(-I "$O/ref-bcrypt"); refsrc="$EXT/bcrypt-3.1.20/ext/mri" ;;
    *) echo "unknown ext $e"; continue ;;
  esac
  # gems not bundled with the reference ruby: build a CRuby copy with its own mkmf
  if [ ${#refinc[@]} -gt 0 ]; then
    rd="${refinc[1]}"
    if [ ! -d "$rd" ]; then
      mkdir -p "$rd"
      (cd "$rd" && "$REF" "$refsrc/extconf.rb" >/dev/null && make -s >/dev/null 2>&1 && mkdir -p msgpack && cp *.so msgpack/ 2>/dev/null)
    fi
  fi
  (cd "$O" && timeout 60 "$REF" "${inc[@]}" "${refinc[@]}" "$script" >"$O/$e.ref" 2>&1)
  (cd "$O" && timeout 120 "$JD" "${inc[@]}" -I "$O" "$script" >"$O/$e.jd" 2>&1)
  if diff -u "$O/$e.ref" "$O/$e.jd" >"$O/$e.diff"; then
    echo "ok   $e ($(wc -l <"$O/$e.ref") lines)"; pass=$((pass+1))
  else
    echo "FAIL $e"; head -40 "$O/$e.diff"; fail=$((fail+1))
  fi
done
echo "ext: $pass passed, $fail failed"
[ $fail -eq 0 ]
