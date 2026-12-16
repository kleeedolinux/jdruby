#!/usr/bin/env bash
# compat4: switch the shared ~/jdruby/stdlib-4.0 to the bundled-gems-as-gems layout made by
# tools/stdlib_sync.sh (synced into ~/jdruby/stdlib-4.0c4; the C extension .so files are
# copied from the flat dir). The flat dir is kept as ~/jdruby/stdlib-4.0-flat.
#   bash tools/compat4_stdlib_switch.sh          switch
#   bash tools/compat4_stdlib_switch.sh back     roll back
set -eu
J=~/jdruby
if [ "${1:-}" = back ]; then
  [ -d $J/stdlib-4.0-flat ] || { echo "no $J/stdlib-4.0-flat"; exit 1; }
  mv $J/stdlib-4.0 $J/stdlib-4.0c4
  mv $J/stdlib-4.0-flat $J/stdlib-4.0
  echo "rolled back"; exit 0
fi
[ -d $J/stdlib-4.0c4/gems/4.0.0/specifications ] || { echo "run tools/stdlib_sync.sh $J/stdlib-4.0c4 first"; exit 1; }
[ -e $J/stdlib-4.0-flat ] && { echo "$J/stdlib-4.0-flat exists already"; exit 1; }
mv $J/stdlib-4.0 $J/stdlib-4.0-flat
mv $J/stdlib-4.0c4 $J/stdlib-4.0
echo "switched: bundled gems in $J/stdlib-4.0/gems/4.0.0 (flat copy: $J/stdlib-4.0-flat)"
