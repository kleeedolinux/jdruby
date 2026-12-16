#!/usr/bin/env bash
# rt23: copy the given repo-relative files into box slot $1 (same relative
# path) without re-uploading the whole tree.  usage: rt23_send.sh <slot> <file>...
set -euo pipefail
SLOT="${1:?slot}"; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
[ -f "$ROOT/tools/box.env" ] && . "$ROOT/tools/box.env"
KEY="${JDRUBY_KEY:?set JDRUBY_KEY}"
KH="${JDRUBY_KNOWN_HOSTS:-$HOME/.ssh/known_hosts}"
HOST="ubuntu@$(cat "${JDRUBY_IP_FILE:-${TMPDIR:-/tmp}/jdruby_box_ip}")"
cd "$ROOT"
for f in "$@"; do
  scp -q -i "$KEY" -o UserKnownHostsFile="$KH" -o ConnectTimeout=15 "$f" "$HOST:jdruby/$SLOT/$f"
done
