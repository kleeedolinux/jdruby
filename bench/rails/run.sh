#!/usr/bin/env bash
# Rails benchmark harness (runs on the box). App made once by bench/rails/setup.sh.
#   bash bench/rails/run.sh jd|cruby boot   [reps]
#   bash bench/rails/run.sh jd|cruby server [secs] [warm_secs]
#   bash bench/rails/run.sh jd|cruby test   [reps]
# env: JD (jdruby binary), W (default ~/perf1/apps/<impl>), PORT (default 3600+$$%300),
#      YJIT=1 (cruby with --yjit), PERF=<file> (sudo perf record -g into <file>; server:
#      attached after warm-up for the measured window only), PERF_OPTS (default "-g -F 999"),
#      OUT (dir for logs, default $W/runs). Any JDRUBY_* variables pass through to the process.
# Prints one "result ..." line per run: wall s, peak RSS MB (VmHWM), req/s for server.
set -u
IMPL="${1:?jd|cruby}"; MODE="${2:?boot|server|test}"
W="${W:-$HOME/perf1/apps/$IMPL}"; APP="$W/app"; OUT="${OUT:-$W/runs}"; mkdir -p "$OUT"
PORT="${PORT:-$((3600 + $$ % 300))}"
CLIENT="${CLIENT:-$HOME/jdruby/ref/bin/ruby}"
LOAD_SCRIPT="${LOAD_SCRIPT:-$(dirname "$0")/../../tools/rails_load.rb}"
C="$HOME/cmp1"
BIN="$(mktemp -d)"; trap 'rm -rf "$BIN"' EXIT
case "$IMPL" in
  jd) JD="${JD:-$HOME/perf1/bin/jdruby}"; export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
      export JDRUBY_LIB="${JDRUBY_LIB:-$HOME/perf1/lib:$HOME/jdruby/stdlib-4.0}"; ln -sf "$JD" "$BIN/jdruby"; RB="$BIN/jdruby" ;;
  cruby) export GEM_HOME="$C/gems" GEM_PATH="$C/gems" PATH="$C/ruby/bin:$PATH"
      if [ "${YJIT:-0}" = 1 ]; then export RUBYOPT_EXTRA=--yjit; fi
      printf '#!/bin/sh\nexec %s/ruby/bin/ruby $RUBYOPT_EXTRA "$@"\n' "$C" > "$BIN/jdruby"; chmod +x "$BIN/jdruby"; RB="$BIN/jdruby" ;;
esac
export PATH="$BIN:$PATH"
[ -d "$APP" ] || { echo "no app at $APP: run bench/rails/setup.sh $IMPL"; exit 2; }
load() { cut -d' ' -f1 /proc/loadavg; }
PO="${PERF_OPTS:--g -F 999}"
if [ -n "${PERF:-}" ]; then case "$PERF" in /*) ;; *) PERF="$PWD/$PERF" ;; esac; fi

# run_measured <tag> cmd... : wall + peak RSS of a process tree root (exec'd)
run_measured() {
  local tag="$1"; shift; local t0 hwm=0 v pid rc l0
  l0=$(load); t0=$(date +%s.%N)
  if [ -n "${PERF:-}" ]; then
    ( cd "$APP" && exec sudo -E env PATH="$PATH" perf record $PO -o "$PERF" -- sudo -E -u "$(id -un)" env PATH="$PATH" "$@" ) > "$OUT/$tag.log" 2>&1 < "${STDIN:-/dev/null}" &
  else
    ( cd "$APP" && exec "$@" ) > "$OUT/$tag.log" 2>&1 < "${STDIN:-/dev/null}" &
  fi
  pid=$!
  while kill -0 $pid 2>/dev/null; do
    for p in $pid $(pgrep -P $pid 2>/dev/null); do
      v=$(awk '/VmHWM/ {print $2}' /proc/$p/status 2>/dev/null); [ -n "$v" ] && [ "$v" -gt "$hwm" ] && hwm=$v
    done
    sleep 0.05
  done
  wait $pid; rc=$?
  printf 'result %s %s wall %.2f s peak_rss %d MB rc=%d load %s\n' "$IMPL${YJIT:+-yjit}" "$tag" "$(echo "$(date +%s.%N) - $t0" | bc)" $((hwm / 1024)) $rc "$l0"
}

case "$MODE" in
  boot) for i in $(seq 1 "${3:-1}"); do run_measured boot "$RB" bin/rails runner 1; done ;;
  test) for i in $(seq 1 "${3:-1}"); do run_measured test "$RB" bin/rails test; grep -aE '^[0-9]+ runs' "$OUT/test.log" | tail -1; done ;;
  server)
    SECS="${3:-30}"; WARM="${4:-0}"
    # every run starts from the same empty migrated development DB (the load POSTs posts and
    # /posts lists all of them: without the reset req/s falls run after run)
    if [ ! -f "$W/db0/development.sqlite3" ]; then
      rm -rf "$W/db0" "$APP"/storage/development.sqlite3*; mkdir -p "$W/db0"
      ( cd "$APP" && env -u JDRUBY_GC_STATS -u JDRUBY_MEM_STATS -u JDRUBY_STATS "$RB" bin/rails db:migrate > "$OUT/db0.log" 2>&1 )
      cp "$APP"/storage/development.sqlite3* "$W/db0/"   # with -wal/-shm (WAL mode)
    fi
    rm -f "$APP"/storage/development.sqlite3*; cp "$W/db0/"* "$APP/storage/"
    cp "$(dirname "$0")/perf1_stop.rb" "$APP/config/initializers/zz_perf1_stop.rb"
    CTL="$OUT/ctl"; rm -rf "$CTL"; mkdir -p "$CTL"; export PERF1_CTL="$CTL"
    snap() { touch "$CTL/snap"; for i in $(seq 1 100); do [ -f "$CTL/snap" ] || break; sleep 0.1; done; }
    ( cd "$APP" && exec "$RB" bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$OUT/server.log" 2>&1 < /dev/null &
    SP=$!
    "$CLIENT" -e 'require "net/http"; t = Time.now
      begin; Net::HTTP.get_response(URI("http://127.0.0.1:#{ARGV[0]}/up")); rescue SystemCallError; raise if Time.now - t > 180; sleep 0.3; retry; end' "$PORT" || { echo "server did not come up"; kill $SP; exit 1; }
    # the server process itself (puma may exec; bin/rails runs in-process)
    hwm0=$(awk '/VmHWM/ {print $2}' /proc/$SP/status)
    if [ "$WARM" != 0 ]; then timeout $((WARM + 60)) "$CLIENT" "$LOAD_SCRIPT" "$PORT" "$WARM" > "$OUT/warm.log" 2>&1; fi
    hwmw=$(awk '/VmHWM/ {print $2}' /proc/$SP/status)
    PP=; snap
    if [ -n "${PERF:-}" ]; then sudo perf record $PO -p $SP -o "$PERF" -- sleep "$SECS" > "$OUT/perf.log" 2>&1 & PP=$!; fi
    l0=$(load)
    timeout $((SECS + 60)) "$CLIENT" "$LOAD_SCRIPT" "$PORT" "$SECS" > "$OUT/load.log" 2>&1
    grep '^latency ' "$OUT/load.log"
    [ -n "$PP" ] && wait $PP
    hwm1=$(awk '/VmHWM/ {print $2}' /proc/$SP/status); rss1=$(awk '/VmRSS/ {print $2}' /proc/$SP/status)
    snap
    # GC.stat deltas over the measured window, per request
    "$CLIENT" -e 'a, b = File.readlines(ARGV[0]).last(2).map { |l| eval(l) }; n = File.read(ARGV[1])[/GET (\d+) POST (\d+)/] ? $1.to_i + $2.to_i : 0
      exit if a.nil? || b.nil? || n == 0; d = ->(k) { (b[:gc][k] || 0) - (a[:gc][k] || 0) }; s = b[:t] - a[:t]
      puts format("gcstat window %.1fs requests %d: gc_count %d (minor %d major %d) gc_time %s ms, allocated objs %d (%.0f/request, %.0f/s)",
        s, n, d.(:count), d.(:minor_gc_count), d.(:major_gc_count), b[:gc].key?(:time) ? d.(:time).to_s : "n/a", d.(:total_allocated_objects), d.(:total_allocated_objects).to_f / n, d.(:total_allocated_objects) / s)
      puts "count_objects end: #{b[:objs].inspect[0, 400]}"' "$CTL/gcstat.txt" "$OUT/load.log" 2>&1 | sed 's/^/  /'
    # stats hooks (JDRUBY_*_STATS) print at exit: stop through the initializer (signals do not reach puma's traps on JDRuby)
    touch "$CTL/stop"; for i in $(seq 1 300); do kill -0 $SP 2>/dev/null || break; sleep 0.1; done
    kill -0 $SP 2>/dev/null && { echo "note: server did not stop in 30 s, killed (no exit stats)"; kill -9 $SP; }
    printf 'result %s server %s rss_before %d MB after_warm %d MB peak %d MB rss_end %d MB load %s\n' "$IMPL${YJIT:+-yjit}" "$(tail -1 "$OUT/load.log")" $((hwm0/1024)) $((hwmw/1024)) $((hwm1/1024)) $((rss1/1024)) "$l0" ;;
esac
