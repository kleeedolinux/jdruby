#!/usr/bin/env bash
# Run a command on the box in slot $1 WITHOUT re-extracting the checkout.
set -euo pipefail
SLOT="${1:?slot}"; shift
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ -f "$ROOT/tools/box.env" ] && . "$ROOT/tools/box.env"
KEY="${JDRUBY_KEY:?set JDRUBY_KEY (see tools/box.sh)}"
KH="${JDRUBY_KNOWN_HOSTS:-$HOME/.ssh/known_hosts}"
HOST="ubuntu@$(cat "${JDRUBY_IP_FILE:-${TMPDIR:-/tmp}/jdruby_box_ip}")"
ssh -i "$KEY" -o UserKnownHostsFile="$KH" -o ConnectTimeout=15 "$HOST" "source ~/.cargo/env; cd ~/jdruby/$SLOT; export CARGO_TARGET_DIR=~/jdruby/target-$SLOT LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib CARGO_TERM_COLOR=never; $*"
