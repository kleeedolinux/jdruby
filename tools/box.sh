#!/usr/bin/env bash
# Ship the working tree to the Linux build box (an EC2 instance) and run a
# command there.
#   tools/box.sh <slot> <command...>
# <slot> is a private checkout + cargo target dir on the box (~/jdruby/<slot>,
# ~/jdruby/target-<slot>), so parallel workers never fight over cargo locks.
# Nothing is built locally. Settings (ssh key, instance id, region) come from
# the environment or from the untracked file tools/box.env:
#   JDRUBY_KEY, JDRUBY_INSTANCE, JDRUBY_REGION, JDRUBY_KNOWN_HOSTS, JDRUBY_IP_FILE
set -euo pipefail
SLOT="${1:?usage: tools/box.sh <slot> <command...>}"; shift
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ -f "$ROOT/tools/box.env" ] && . "$ROOT/tools/box.env"
KEY="${JDRUBY_KEY:?set JDRUBY_KEY (see tools/box.sh)}"
KH="${JDRUBY_KNOWN_HOSTS:-$HOME/.ssh/known_hosts}"
IPF="${JDRUBY_IP_FILE:-${TMPDIR:-/tmp}/jdruby_box_ip}"
IID="${JDRUBY_INSTANCE:?set JDRUBY_INSTANCE (see tools/box.sh)}"
REGION="${JDRUBY_REGION:-us-east-1}"
SSH=(ssh -i "$KEY" -o UserKnownHostsFile="$KH" -o StrictHostKeyChecking=accept-new
     -o ConnectTimeout=15 -o ServerAliveInterval=30)

ip() { cat "$IPF" 2>/dev/null || true; }
refresh_ip() {
  # keep the cached address when the lookup fails (network blip): an empty
  # file would break every later call
  local new
  new="$(aws ec2 describe-instances --instance-ids "$IID" --region "$REGION" \
    --query "Reservations[0].Instances[0].PublicIpAddress" --output text 2>/dev/null || true)"
  case "$new" in [0-9]*.[0-9]*.[0-9]*.[0-9]*) printf '%s' "$new" > "$IPF" ;; esac
}
[ -n "$(ip)" ] || refresh_ip
if ! "${SSH[@]}" "ubuntu@$(ip)" true 2>/dev/null; then
  refresh_ip   # the box changes public IP whenever it is restarted
fi
HOST="ubuntu@$(ip)"

cd "$ROOT"
tar czf - --exclude=./target --exclude=./.git --exclude=./.claude --exclude=./site --exclude=./brand . |
  "${SSH[@]}" "$HOST" "mkdir -p ~/jdruby/$SLOT && cd ~/jdruby/$SLOT && \
    find . -mindepth 1 -maxdepth 1 ! -name vendor-cache -exec rm -rf {} + && tar xzf - 2>/dev/null"

CMD="$*"
"${SSH[@]}" "$HOST" "source ~/.cargo/env; cd ~/jdruby/$SLOT; \
  export CARGO_TARGET_DIR=~/jdruby/target-$SLOT LLVM_SYS_181_PREFIX=/usr/lib/llvm-18 \
         LLVM_SYS_180_PREFIX=/usr/lib/llvm-18 LIBCLANG_PATH=/usr/lib/llvm-18/lib \
         CARGO_TERM_COLOR=never; $CMD"
