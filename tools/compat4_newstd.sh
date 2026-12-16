#!/usr/bin/env bash
# compat4: run a command with ~/jdruby/stdlib-4.0c4 (new bundled-gems layout) bind-mounted over
# ~/jdruby/stdlib-4.0 in a private mount namespace (other workers keep seeing the old dir).
#   bash tools/compat4_newstd.sh <command...>
exec sudo --preserve-env unshare -m -- bash -c 'mount --bind "$HOME/jdruby/stdlib-4.0c4" "$HOME/jdruby/stdlib-4.0" && exec sudo --preserve-env -u "$SUDO_USER" "$@"' compat4 "$@"
