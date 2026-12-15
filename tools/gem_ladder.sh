#!/usr/bin/env bash
# Run tools/gemtest.sh over a list of gems from a private snapshot of this checkout, so a
# concurrent tools/box.sh re-extract cannot disturb it. Detaches; results in $GT/<name>.log.
#   tools/gem_ladder.sh <name> <gem[@version]>...     (env as for gemtest.sh)
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
N="${1:?usage: tools/gem_ladder.sh <name> <gem>...}"; shift
GT="${GT:-$HOME/jdruby/gems-test}"
SNAP="$HOME/jdruby/gemsnap-$N"
mkdir -p "$GT"
rsync -a --delete --exclude=target "$ROOT/" "$SNAP/"
# the binary is snapshotted too: a rebuild in the slot must not change a running ladder
cp "${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}" "$SNAP/jdruby.bin"
export JD="$SNAP/jdruby.bin"
nohup bash -c '
  for g in "$@"; do
    case "$g" in *@*) bash "'"$SNAP"'/tools/gemtest.sh" "${g%@*}" "${g#*@}" ;; *) bash "'"$SNAP"'/tools/gemtest.sh" "$g" ;; esac
  done; echo DONE' _ "$@" > "$GT/$N.log" 2>&1 < /dev/null &
echo "started $N -> $GT/$N.log"
