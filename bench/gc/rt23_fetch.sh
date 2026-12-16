#!/usr/bin/env bash
# rt23: copy the given repo-relative files FROM box slot $1 into the local
# tree (landing of files only rt23 owns).  usage: rt23_fetch.sh <slot> <file>...
set -euo pipefail
SLOT="${1:?slot}"; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
[ -f "$ROOT/tools/box.env" ] && . "$ROOT/tools/box.env"
KEY="${JDRUBY_KEY:?set JDRUBY_KEY}"
KH="${JDRUBY_KNOWN_HOSTS:-$HOME/.ssh/known_hosts}"
HOST="ubuntu@$(cat "${JDRUBY_IP_FILE:-${TMPDIR:-/tmp}/jdruby_box_ip}")"
cd "$ROOT"
for f in "$@"; do
  scp -q -i "$KEY" -o UserKnownHostsFile="$KH" -o ConnectTimeout=15 "$HOST:jdruby/$SLOT/$f" "$f.rt23new"
done
for f in "$@"; do mv "$f.rt23new" "$f"; done
