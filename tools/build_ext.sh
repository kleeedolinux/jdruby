#!/usr/bin/env bash
# Build a C extension against JDRuby's headers (include/).
#   tools/build_ext.sh <dir | file.c ...> -o name.so [-D... -I... other cc flags]
# A directory means every *.c in it. Undefined rb_* symbols stay unresolved in
# the .so and bind to the jdruby executable (linked with -rdynamic) at dlopen.
# Env: CC (default cc), CFLAGS (default -O2 -g), EXT_DEFS (extra -D flags,
# e.g. the $defs an extconf.rb would produce).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CC="${CC:-cc}"
out=""
srcs=()
flags=()
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -*) flags+=("$1"); shift ;;
    *)
      if [ -d "$1" ]; then
        for f in "$1"/*.c; do srcs+=("$f"); done
        flags+=("-I$1")
      else
        srcs+=("$1"); flags+=("-I$(dirname "$1")")
      fi
      shift ;;
  esac
done
[ -n "$out" ] || { echo "build_ext.sh: missing -o name.so" >&2; exit 2; }
[ ${#srcs[@]} -gt 0 ] || { echo "build_ext.sh: no sources" >&2; exit 2; }
# shellcheck disable=SC2086
exec "$CC" ${CFLAGS:--O2 -g} -fPIC -shared -fvisibility=default -Wno-unused-function \
  -I"$ROOT/include" ${EXT_DEFS:-} "${flags[@]}" "${srcs[@]}" -o "$out"
