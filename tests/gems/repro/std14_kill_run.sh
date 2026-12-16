#!/usr/bin/env bash
# kill a detached gem_rails_all.sh run of the given tag (its subshell + children)
T="${1:?tag}"
for p in $(pgrep -f "snap-$T/"); do kill "$p" 2>/dev/null; done
sleep 2
pgrep -fa "snap-$T/" | head -3
echo killed
