#!/usr/bin/env bash
# rt19: kill and delete stale rt17-final / rt18 leftovers on the box.
for p in $(pgrep -f 'jdruby/(rt17-final|rt18)' ); do
  [ "$p" != "$$" ] && kill "$p" 2>/dev/null
done
cd "$HOME/jdruby" || exit 1
rm -rf rt17-final rt18 rt18-alloc rt18-fb rt18-out2 rt18-loop rt18-fresh-* target-rt18*
ls -d rt17-final rt18* 2>/dev/null
echo cleaned
