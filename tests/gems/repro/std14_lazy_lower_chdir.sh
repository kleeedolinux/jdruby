#!/usr/bin/env bash
# Lazy lowering re-reads a method's source on its first call; a script loaded by a RELATIVE path
# breaks after Dir.chdir ("is lowered on its first call, but its source changed or is gone").
# actionview test/template/digestor_test.rb (setup does Dir.chdir into a tmp copy): 41 E.
#   JD=<jdruby> bash tests/gems/repro/std14_lazy_lower_chdir.sh   (CRuby prints "ok" 3 times)
JD="${JD:?JD}"
D=$(mktemp -d); mkdir -p "$D/t" "$D/sub"
cp "$(dirname "$0")/std14_lazy_lower_chdir.rb" "$D/t/rel.rb"
(cd "$D" && "$JD" t/rel.rb)
rm -rf "$D"
