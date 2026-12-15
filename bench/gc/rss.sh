#!/usr/bin/env bash
# Peak RSS (MB) and wall time of every bench/ program (bench/gc excluded)
# for one or more binaries, side by side:
#   bash bench/gc/rss.sh <binary> [<binary>...]
set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
printf "%-36s" program
for b in "$@"; do printf " %22s" "$(basename "$b")"; done
echo
for f in $(cd "$ROOT" && find bench -name '*.rb' -not -path 'bench/gc/*' | sort); do
  printf "%-36s" "$f"
  for b in "$@"; do
    tf=$(mktemp)
    /usr/bin/time -o "$tf" -f "%M %e" timeout 120 "$b" "$ROOT/$f" >/dev/null 2>&1
    read -r kb s < "$tf"
    rm -f "$tf"
    printf " %12s MB %6s s" "$((kb / 1024))" "$s"
  done
  echo
done
