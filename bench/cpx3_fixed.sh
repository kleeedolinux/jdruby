#!/usr/bin/env bash
# cpx3 copy of cpx_fixed.sh (CPX_EXIT_WAIT=n: wait up to n/2 s for a clean exit, so exit reports print)
# cpx: deterministic instruction count per Rails request (load independent: no lane).
# Starts the server, runs WARM fixed-order requests on one connection, then counts
# user instructions of the server process over the next N requests (same order,
# same database state in every run), so two builds/switches compare to ~0.3%.
#   bash bench/cpx_fixed.sh <tag> jd|yjit|cruby <jdruby binary or -> [VAR=val ...]
# env: CPX_WARM (default 1000), CPX_N (default 1000), CPX_PERF=1 (also record an
#      instruction profile with call graphs into ~/cpxw/fx/<tag>/perf.data)
# Prints: "fx <tag> <impl>: <M instr/req> M instr/req, <M cycles/req> M cyc/req, IPC ..., rss ..."
TAG="${1:?tag}"; IMPL="${2:?impl}"; BIN="${3:?bin}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
WARM="${CPX_WARM:-1000}"; N="${CPX_N:-1000}"
OUT=~/cpxw/fx/$TAG; rm -rf "$OUT"; mkdir -p "$OUT"
C="$HOME/cmp1"; CLIENT="$HOME/jdruby/ref/bin/ruby"
BINDIR="$OUT/bin"; mkdir -p "$BINDIR"
case "$IMPL" in
  jd) SRC=~/perf1/apps/jd; cp "$BIN" "$BINDIR/jdruby"; RB="$BINDIR/jdruby"
      export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
      export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0" ;;
  yjit|cruby) SRC=~/perf1/apps/cruby
      export GEM_HOME="$C/gems" GEM_PATH="$C/gems"
      X=""; [ "$IMPL" = yjit ] && X="--yjit ${YJIT_EXTRA:-}"
      printf '#!/bin/sh\nexec %s/ruby/bin/ruby %s "$@"\n' "$C" "$X" > "$BINDIR/jdruby"; chmod +x "$BINDIR/jdruby"; RB="$BINDIR/jdruby"
      export PATH="$C/ruby/bin:$PATH" ;;
  *) echo "impl?"; exit 2 ;;
esac
export PATH="$BINDIR:$PATH"
W="$OUT/w"; cp -r "$SRC" "$W"; APP="$W/app"; rm -f "$APP"/tmp/pids/*.pid
[ -f "$W/db0/development.sqlite3" ] || { echo "no db0 in $SRC (run bench/rails/run.sh server once)"; exit 2; }
rm -f "$APP"/storage/development.sqlite3*; cp "$W/db0/"* "$APP/storage/"
rm -f "$APP/config/initializers/zz_perf1_stop.rb"
PORT=$((28000 + RANDOM % 900))
ST=; [ -n "${CPX_STATS:-}" ] && ST="JDRUBY_CPX_STATS=$OUT/cpx.txt"
PFX=; [ -n "${CPX_NOASLR:-}" ] && PFX="setarch x86_64 -R"
( cd "$APP" && exec $PFX env $ST "$@" "$RB" bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$OUT/server.log" 2>&1 < /dev/null &
SP=$!
"$CLIENT" -e 'require "net/http"; t = Time.now
  begin; Net::HTTP.get_response(URI("http://127.0.0.1:#{ARGV[0]}/up")); rescue SystemCallError; raise if Time.now - t > 180; sleep 0.3; retry; end' "$PORT" || { echo "server did not come up"; kill $SP; exit 1; }
"$CLIENT" "$SLOT/bench/cpx_load.rb" "$PORT" "$WARM" "$OUT/author" > "$OUT/warm.log" 2>&1 || { echo "warm failed: $(tail -1 "$OUT/warm.log")"; kill -9 $SP; exit 1; }
[ -n "$ST" ] && { sleep 2.6; cp "$OUT/cpx.txt" "$OUT/cpx0.txt"; cp "$OUT/cpx.txt.builtins" "$OUT/b0.txt" 2>/dev/null; }
EV="instructions:u,cycles:u,instructions:k,cycles:k"
# cpx3: --no-inherit: the out-of-process compile server (a child, comm "exe") that
# happens to compile in the window is not counted. That child was the "high mode"
# of cpx_fixed.sh (+3..12 M instr/request in some runs). CPX_INHERIT=1: as before.
NI=--no-inherit; [ -n "${CPX_INHERIT:-}" ] && NI=
sudo perf stat $NI -x, -e "$EV" -p $SP -o "$OUT/stat.csv" > /dev/null 2>&1 &
PS=$!
PR=
if [ -n "${CPX_PERF:-}" ]; then
  sudo perf record -q -e "${CPX_PERF_EV:-instructions:u}" -c "${CPX_PERIOD:-200003}" -g -p $SP -o "$OUT/perf.data" > /dev/null 2>&1 & PR=$!
fi
sleep 0.5
CPX_ONLY="${CPX_ONLY:-}" "$CLIENT" "$SLOT/bench/cpx_load.rb" "$PORT" "$N" "$OUT/author" > "$OUT/load.log" 2>&1; RC=$?
sudo pkill -INT -P $PS 2>/dev/null; sudo kill -INT $PS 2>/dev/null; wait $PS 2>/dev/null
if [ -n "$PR" ]; then sudo pkill -INT -P $PR 2>/dev/null; sudo kill -INT $PR 2>/dev/null; wait $PR 2>/dev/null; sudo chown "$(id -u)" "$OUT/perf.data"; fi
[ -n "$ST" ] && { sleep 2.6; cp "$OUT/cpx.txt" "$OUT/cpx1.txt"; cp "$OUT/cpx.txt.builtins" "$OUT/b1.txt" 2>/dev/null; [ -f "$OUT/b1.txt" ] && awk -v n="$N" 'NR == FNR {a[$2] = $1; next} {printf "%9.1f %s\n", ($1 - a[$2]) / n, $2}' "$OUT/b0.txt" "$OUT/b1.txt" | sort -rn > "$OUT/builtins_per_req.txt"; }
RSS=$(awk '/VmRSS/ {print $2}' /proc/$SP/status); HWM=$(awk '/VmHWM/ {print $2}' /proc/$SP/status)
kill $SP 2>/dev/null; for _i in $(seq 1 ${CPX_EXIT_WAIT:-1}); do kill -0 $SP 2>/dev/null || break; sleep 0.5; done; kill -9 $SP 2>/dev/null
sudo chown "$(id -u)" "$OUT/stat.csv" 2>/dev/null
echo "$N" > "$OUT/n"
[ "$RC" = 0 ] || echo "LOAD FAILED: $(tail -1 "$OUT/load.log")"
awk -F, -v n="$N" -v tag="$TAG" -v impl="$IMPL" -v rss="$RSS" -v hwm="$HWM" '
  $3 == "instructions:u" {iu = $1} $3 == "cycles:u" {cu = $1} $3 == "instructions:k" {ik = $1} $3 == "cycles:k" {ck = $1}
  END {printf "fx %s %s: %.3f M instr/req, %.3f M cyc/req, IPC %.2f, kernel %.3f M instr/req %.3f M cyc/req, rss %d MB peak %d MB\n",
       tag, impl, iu / n / 1e6, cu / n / 1e6, iu / cu, ik / n / 1e6, ck / n / 1e6, rss / 1024, hwm / 1024}' "$OUT/stat.csv"
[ -n "$ST" ] && paste -d" " "$OUT/cpx0.txt" "$OUT/cpx1.txt" | awk -v n="$N" '{d = ($4 - $2) / n; if (d > 0) printf "  %-28s %10.1f /req\n", $1, d}'
rm -rf "$W"; [ -n "${CPX_PERF:-}" ] || rm -rf "$BINDIR"
