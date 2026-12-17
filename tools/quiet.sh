#!/usr/bin/env bash
# Run a command on the box's reserved benchmark cores (4 physical cores:
# cpus 12-15 and their hyperthreads 28-31). Everything else on the box is
# confined to the other cores by
#   sudo systemctl set-property --runtime user.slice   AllowedCPUs=0-11,16-27
#   sudo systemctl set-property --runtime system.slice AllowedCPUs=0-11,16-27
# (runtime only: lost at reboot; re-run those two lines after a restart).
# One measurement at a time: a lock makes concurrent callers wait.
#   bash tools/quiet.sh <command...>
set -euo pipefail
# Re-entrant: a script already running inside the lane (JDRUBY_QUIET_LANE=1)
# calls through directly; taking the lock again would deadlock on itself.
if [ "${JDRUBY_QUIET_LANE:-}" = 1 ]; then exec "$@"; fi
# sudo drops the caller's environment, so switches given as a prefix
# (JDRUBY_X=0 bash tools/quiet.sh cmd) used to be lost silently: pass every
# exported JDRUBY_*/JD/YJIT/RUBY*/GEM_*/RAILS_*/BUNDLE_*/MIMALLOC_* variable on.
pass=()
while IFS= read -r n; do
  case "$n" in
    JDRUBY_*|JD|YJIT|RUBY*|GEM_*|RAILS_*|BUNDLE_*|MIMALLOC_*|W|PORT|CARGO_TARGET_DIR)
      pass+=("$n=${!n}") ;;
  esac
done < <(compgen -e)
exec flock /tmp/jdruby-quiet.lock sudo systemd-run --quiet --scope --slice=bench.slice \
  -p AllowedCPUs=12-15,28-31 --uid="$(id -u)" --gid="$(id -g)" \
  env PATH="$PATH" HOME="$HOME" "${pass[@]}" JDRUBY_QUIET_LANE=1 "$@"
