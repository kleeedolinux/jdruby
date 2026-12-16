#!/usr/bin/env bash
# gcx: run a list of Rails server runs one after another (each waits for the
# quiet lane), output of each to ~/gcxw/q/<tag>.out; "DONE <name>" in
# ~/gcxw/q/<name>.done at the end. Run under nohup from the slot dir.
#   bash bench/gc/gcx_q.sh <name> "<tag>|jd|<bindir>|VAR=v ..." "<tag>|yjit||" ...
NAME="${1:?name}"; shift
D="$(cd "$(dirname "$0")" && pwd)"
mkdir -p ~/gcxw/q
rm -f ~/gcxw/q/"$NAME".done
for spec in "$@"; do
  IFS='|' read -r tag impl bd vars <<< "$spec"
  # shellcheck disable=SC2086
  if [ "$impl" = jd ]; then
    bash "$D/gcx_server.sh" "$tag" jd "$bd" $vars > ~/gcxw/q/"$tag".out 2>&1
  else
    bash "$D/gcx_server.sh" "$tag" "$impl" $vars > ~/gcxw/q/"$tag".out 2>&1
  fi
done
echo "DONE $NAME $(date +%T)" > ~/gcxw/q/"$NAME".done
