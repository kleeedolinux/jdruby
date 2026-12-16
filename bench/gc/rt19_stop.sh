#!/usr/bin/env bash
# rt19: stop running rt19 loops (rt19_loop.sh / rt18_fresh.sh started by rt19)
# and every process executing a binary under ~/jdruby/rt19-bin
for p in $(pgrep -f 'rt19_loop.sh|rt18_fresh.sh'); do
  [ "$p" != "$$" ] && kill "$p" 2>/dev/null
done
sleep 1
for p in $(ls /proc | grep -E '^[0-9]+$'); do
  case "$(readlink /proc/$p/exe 2>/dev/null)" in
    "$HOME"/jdruby/rt19-bin/*) kill "$p" 2>/dev/null ;;
  esac
done
echo stopped
