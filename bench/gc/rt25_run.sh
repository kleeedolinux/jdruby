#!/usr/bin/env bash
# rt25: Rails server run with memory snapshots (copy of the server mode of
# ~/perf1/bench/rails/run.sh). Snapshots (smaps + GC.stat, with
# JDRUBY_GC_MEMSNAP=1 also the JDGC memsnap line) at: boot, warm (after
# warm-up), peak (end of load), idle (IDLE s after load, default 30).
#   env IMPL=jd|cruby [YJIT=1] JD=<bin> W=<appdir> PORT=<p> OUT=<dir> bash rt25_run.sh <secs> <warm>
set -u
IMPL="${IMPL:-jd}"; SECS="${1:-20}"; WARM="${2:-20}"; IDLE="${IDLE:-30}"
W="${W:?W}"; APP="$W/app"; OUT="${OUT:?OUT}"; mkdir -p "$OUT"
PORT="${PORT:?PORT}"
CLIENT="$HOME/jdruby/ref/bin/ruby"; C="$HOME/cmp1"
BIN="$(mktemp -d)"; trap 'rm -rf "$BIN"' EXIT
case "$IMPL" in
  jd) export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
      export JDRUBY_LIB="${JDRUBY_LIB:-$HOME/perf1/lib:$HOME/jdruby/stdlib-4.0}"; ln -sf "$JD" "$BIN/jdruby" ;;
  cruby) export GEM_HOME="$C/gems" GEM_PATH="$C/gems" PATH="$C/ruby/bin:$PATH"
      if [ "${YJIT:-0}" = 1 ]; then export RUBYOPT_EXTRA=--yjit; fi
      printf '#!/bin/sh\nexec %s/ruby/bin/ruby $RUBYOPT_EXTRA "$@"\n' "$C" > "$BIN/jdruby"; chmod +x "$BIN/jdruby" ;;
esac
RB="$BIN/jdruby"; export PATH="$BIN:$PATH"
if [ ! -f "$W/db0/development.sqlite3" ]; then
  rm -rf "$W/db0" "$APP"/storage/development.sqlite3*; mkdir -p "$W/db0"
  ( cd "$APP" && env -u JDRUBY_GC_STATS -u JDRUBY_MEM_STATS -u JDRUBY_GC_MEMSNAP "$RB" bin/rails db:migrate > "$OUT/db0.log" 2>&1 )
  cp "$APP"/storage/development.sqlite3* "$W/db0/"
fi
rm -f "$APP"/storage/development.sqlite3*; cp "$W/db0/"* "$APP/storage/"
cp "$(dirname "$0")/rt25_stop.rb" "$APP/config/initializers/zz_perf1_stop.rb"
CTL="$OUT/ctl"; rm -rf "$CTL"; mkdir -p "$CTL"; export PERF1_CTL="$CTL"
( cd "$APP" && exec "$RB" bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$OUT/server.log" 2>&1 < /dev/null &
SP=$!
"$CLIENT" -e 'require "net/http"; t = Time.now
  begin; Net::HTTP.get_response(URI("http://127.0.0.1:#{ARGV[0]}/up")); rescue SystemCallError; raise if Time.now - t > 180; sleep 0.3; retry; end' "$PORT" || { echo "server did not come up"; kill $SP; exit 1; }
snap() {
  cat /proc/$SP/smaps > "$OUT/smaps.$1" 2>/dev/null
  grep -E "VmRSS|VmHWM" /proc/$SP/status | tr -s ' \t' ' ' | tr '\n' ' ' > "$OUT/status.$1"
  local n0; n0=$(grep -c "JDGC memsnap" "$OUT/server.log")
  [ -n "${JDRUBY_GC_MEMSNAP:-}" ] && touch "$JDRUBY_GC_MEMSNAP"
  touch "$CTL/snap"; for i in $(seq 1 100); do [ -f "$CTL/snap" ] || break; sleep 0.1; done
  echo "$1 $n0" >> "$OUT/snaps.txt"
}
sleep 2; snap boot
timeout $((WARM + 60)) "$CLIENT" "$W/logs/load.rb" "$PORT" "$WARM" > "$OUT/warm.log" 2>&1
snap warm
timeout $((SECS + 60)) "$CLIENT" "$W/logs/load.rb" "$PORT" "$SECS" > "$OUT/load.log" 2>&1
snap peak
sleep "$IDLE"; snap idle
touch "$CTL/gc"; for i in $(seq 1 300); do [ -f "$CTL/gc" ] || break; sleep 0.1; done; sleep 1; snap gc
touch "$CTL/stop"; for i in $(seq 1 300); do kill -0 $SP 2>/dev/null || break; sleep 0.1; done
kill -0 $SP 2>/dev/null && kill -9 $SP
echo "result $IMPL${YJIT:+-yjit} $(tail -1 "$OUT/load.log") $(cat "$OUT/status.boot") | $(cat "$OUT/status.warm") | $(cat "$OUT/status.peak") | $(cat "$OUT/status.idle") | $(cat "$OUT/status.gc")"
python3 "$(dirname "$0")/rt25_attr.py" "$OUT"
