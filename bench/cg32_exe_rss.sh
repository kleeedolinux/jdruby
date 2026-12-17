#!/usr/bin/env bash
# cg32: resident kB of the executable's own mappings by permission, at the
# end of `rails runner` (warm caches, app of bench/cg32_boot.sh).
#   bash bench/cg32_exe_rss.sh <jdruby> [rounds]
B="$(readlink -f "$1")"; R="${2:-3}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
A="$HOME/cg32b/app-jd"
[ -d "$A" ] || { mkdir -p "$HOME/cg32b"; cp -r ~/perf1/apps/jd "$A"; }
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
cd "$A/app" || exit 1
timeout 300 jdruby bin/rails runner 'nil' > /dev/null 2>&1
for r in $(seq 1 "$R"); do
  timeout 300 jdruby bin/rails runner 'STDOUT.puts Process.pid; STDOUT.flush; sleep 4' > /tmp/cg32_exe_pid.$$ 2>/dev/null &
  for i in $(seq 1 100); do [ -s /tmp/cg32_exe_pid.$$ ] && break; sleep 0.1; done
  sleep 1
  P=$(head -1 /tmp/cg32_exe_pid.$$)
  echo "round $r: $(awk -v exe="$B" '/^[0-9a-f]+-[0-9a-f]+ /{m=($6==exe); perm=$2} m && /^Rss:/{r[perm]+=$2} END{for(k in r) printf "%s %d kB  ", k, r[k]}' /proc/$P/smaps) total_rss $(awk '/^VmRSS/{print $2}' /proc/$P/status) kB"
  wait
  rm -f /tmp/cg32_exe_pid.$$
done
rm -rf "$BIN"
