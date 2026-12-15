#!/usr/bin/env bash
# Build an unmodified CRuby C extension with JDRuby's headers.
#   tests/capi/ext.sh <ext-source-dir> <out.so>
# The reference ruby runs the extension's extconf.rb (with CRuby's mkmf) in a
# scratch copy (of the parent dir, for ../shared.h includes) only to learn
# the $defs / extconf.h it would compile with; compilation itself uses
# tools/build_ext.sh (our include/).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REF="${REF:-$HOME/jdruby/ref/bin/ruby}"
src="$(cd "$1" && pwd)"; out="$2"
work="$(mktemp -d /tmp/capi-ext.XXXXXX)"
cp -r "$(dirname "$src")"/. "$work"/
w="$work/$(basename "$src")"
rm -f "$w"/*.o "$w"/Makefile "$w"/extconf.h
defs=""
if [ -f "$w/extconf.rb" ]; then
  (cd "$w" && "$REF" "$src/extconf.rb" >"$w/extconf.log" 2>&1) || { echo "extconf failed:"; tail -20 "$w/extconf.log"; }
  if [ -f "$w/Makefile" ]; then
    defs="$(sed -n 's/^DEFS *= *//p' "$w/Makefile") $(sed -n 's/^CPPFLAGS *= *//p' "$w/Makefile" | grep -o -- '-D[^ ]*' | tr '\n' ' ')"
    srcs="$(sed -n 's/^SRCS *= *//p' "$w/Makefile")"
  fi
fi
[ -f "$w/extconf.h" ] && defs="$defs -DRUBY_EXTCONF_H=\"extconf.h\""
mkdir -p "$(dirname "$out")"
echo "defs: $defs"
files=()
files=("$w")
EXT_DEFS="$defs" "$ROOT/tools/build_ext.sh" "${files[@]}" -I"$w" -o "$out" ${EXT_CFLAGS:-}
echo "built $out"
