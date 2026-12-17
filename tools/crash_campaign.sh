#!/usr/bin/env bash
# Crash campaign: run a scenario many times in parallel and capture every
# abnormal exit (signal, abort, panic, "JDGC:" message, timeout).
#   bash tools/crash_campaign.sh <scenario> <runs> <parallel> [VAR=val ...]
# Scenarios: bundle_cold, bundle_warm, concerns, attr_thread, conform_stress,
#   stdlib_stress, fork_threads, cache_share, app_flow, or "cmd:<shell command>"
#   (runs in a fresh work dir $W, run number $RUN, binary dir on PATH).
# Env: JD (binary, default $CARGO_TARGET_DIR/release/jdruby), LIBDIR (default
#   <repo>/lib), OUT (default ~/jdruby/campaign/<scenario>), TMO (s, default 600).
# Output: one line per failing run + summary "<scenario>: F bad of N";
#   $OUT/fail<i>.log keeps log, rc, command, env of each failure. Core files
#   are not collected here; JDRUBY_SEGV_BT=1 is always set.
set -u
SC="$1"; N="$2"; P="$3"; shift 3
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
JD="${JD:-$CARGO_TARGET_DIR/release/jdruby}"
LIBDIR="${LIBDIR:-$ROOT/lib}"
OUT="${OUT:-$HOME/jdruby/campaign/$(echo "$SC" | tr -c 'A-Za-z0-9_\n' _)}"
TMO="${TMO:-600}"
rm -rf "$OUT"; mkdir -p "$OUT"
BIN="$OUT/bin"; mkdir -p "$BIN"; ln -sf "$JD" "$BIN/jdruby"
export PATH="$BIN:$PATH" JDRUBY_SEGV_BT=1 ROOT
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$LIBDIR:$HOME/jdruby/stdlib-4.0"
for kv in "$@"; do export "$kv"; done
RAILS_SRC="${RAILS_SRC:-$HOME/jdruby/ext/rails}"
SUITE="BUNDLE_GEMFILE=$ROOT/tests/gems/rails_suite/Gemfile PARALLEL_WORKERS=1 NO_FORK=1"
TEMPLATE="$OUT/template"
case "$SC" in
  bundle_cold|bundle_warm)
    ( cd "$OUT" && mkdir -p template && cd template && \
      timeout 300 jdruby "$GEM_HOME/bin/rails" new app --skip-bundle --skip-git --skip-system-test ) >"$OUT/template.log" 2>&1 </dev/null \
      || { echo "template rails new failed"; tail -20 "$OUT/template.log"; exit 1; } ;;
esac
cmd_for() {
  case "$SC" in
    bundle_cold) echo "export XDG_CACHE_HOME=\$W/cache; cp -r $TEMPLATE/app \$W/app && cd \$W/app && jdruby \$GEM_HOME/bin/bundle install" ;;
    bundle_warm) echo "cp -r $TEMPLATE/app \$W/app && cd \$W/app && jdruby \$GEM_HOME/bin/bundle install" ;;
    concerns) echo "cd $RAILS_SRC/actionpack && env $SUITE jdruby -Itest -Ilib test/dispatch/routing/concerns_test.rb" ;;
    attr_thread) echo "cd $RAILS_SRC/activesupport && env $SUITE jdruby -Itest -Ilib test/core_ext/module/attribute_accessor_per_thread_test.rb" ;;
    conform_stress) echo "for t in 0 1 2; do JDRUBY_TIER=\$t JDRUBY_GC_STRESS=1 python3 $ROOT/tools/conform.py --impl $JD --baseline $ROOT/tests/baseline.json --quiet > \$W/c\$t.txt 2>&1; grep TOTAL \$W/c\$t.txt | grep -q '100.0' || { echo TIER \$t FAIL; cat \$W/c\$t.txt; exit 3; }; done" ;;
    stdlib_stress) echo "JDRUBY_GC_STRESS=1 bash $ROOT/tools/stdlib_test.sh $JD" ;;
    fork_threads) echo "jdruby $ROOT/bench/crash1_fork_threads.rb" ;;
    cache_share) echo "export XDG_CACHE_HOME=$OUT/sharedcache; cd $RAILS_SRC/activesupport && env $SUITE jdruby -Itest -Ilib test/core_ext/module/attribute_accessor_per_thread_test.rb" ;;
    app_flow) echo "W=\$W LOAD_SECS=10 JD=$JD bash $ROOT/tools/gem_rails_app.sh > \$W/flow.txt 2>&1; cat \$W/flow.txt; grep -q 'fails: 0' \$W/flow.txt || { grep -lE 'SIGSEGV|fatal signal|panicked|JDGC:' \$W/logs/* | xargs -r tail -n 80; exit 3; }" ;;
    cmd:*) echo "${SC#cmd:}" ;;
    *) echo "unknown scenario $SC" >&2; exit 2 ;;
  esac
}
CMD="$(cmd_for)" || exit 2
one() {
  local i="$1" W="$OUT/w$1"
  rm -rf "$W"; mkdir -p "$W"
  # ports: a free port, locked box-wide (mkdir is atomic) so concurrent campaigns and
  # other users' servers never share one: a shared port made old app_flow runs fail
  # with EADDRINUSE or got /posts answered by a foreign app ("no jd css link").
  local p lk="" k
  for k in $(seq 0 400); do
    p=$((PBASE + (i * 7 + k) % 2200))
    if mkdir "/tmp/jd_portlock_$p" 2>/dev/null; then
      if (exec 3<>"/dev/tcp/127.0.0.1/$p") 2>/dev/null; then rmdir "/tmp/jd_portlock_$p"; continue; fi
      lk="/tmp/jd_portlock_$p"; break
    fi
  done
  ( export W RUN="$i" PORT="$p"; cd "$W" && timeout -s KILL "$TMO" bash -c "$CMD" ) >"$W.log" 2>&1 </dev/null
  local rc=$?
  [ -n "$lk" ] && rmdir "$lk" 2>/dev/null
  local sig=""
  grep -qE 'SIGSEGV|SIGBUS|SIGABRT|fatal signal|panicked at|JDGC:|Segmentation|core dumped' "$W.log" && sig=1
  if [ $rc -ge 124 ] || [ -n "$sig" ] || { [ $rc -ne 0 ] && [ "$SC" != conform_stress ]; }; then
    { echo "### run $i rc=$rc"; echo "### cmd: $CMD"; echo "### env:"; env | grep -E '^JDRUBY_|^XDG|^GEM' ; cat "$W.log"; } >"$OUT/fail$i.log"
    local s; s="$(grep -m1 -E 'SIGSEGV|SIGBUS|SIGABRT|fatal signal|panicked at|JDGC:|Error' "$W.log" | cut -c1-160)"
    # crash = signal / abort / panic / JDGC message / timeout (vs a plain failure)
    if [ $rc -ge 124 ] || [ -n "$sig" ] || grep -rqE 'fatal signal|panicked at|JDGC:|JDGC verify|JDGC check' "$W" 2>/dev/null; then touch "$OUT/crash$i"; fi
    [ -z "$s" ] && s="$(grep -rhm1 -E 'SIGSEGV|SIGBUS|SIGABRT|fatal signal|panicked at|JDGC:' "$W" 2>/dev/null | head -1 | cut -c1-160)"
    echo "run $i rc=$rc sig: ${s:-none}"
    # keep the work dir (logs of multi-step scenarios), minus bulky caches
    rm -rf "$W/cache" "$W"/*/vendor 2>/dev/null; mv "$W" "$OUT/keep$i"
  fi
  rm -rf "$W" "$W.log"
}
# below the kernel ephemeral range (32768-60999): a client socket's local port there
# made "rails server" fail with EADDRINUSE although nothing listened on it
PBASE=$((10000 + ($$ % 10) * 2200))
export -f one; export OUT CMD SC TMO PBASE
seq "$N" | xargs -P "$P" -I{} bash -c 'one {}'
bad=$(ls "$OUT"/fail*.log 2>/dev/null | wc -l)
crashes=$(ls "$OUT"/crash* 2>/dev/null | wc -l)
echo "$SC: $bad bad of $N, $crashes crashes (load $(cut -d' ' -f1-3 /proc/loadavg))"
# per-cause summary: first failing step + its first error line (logs stay in $OUT/fail*.log, keep*/)
if [ "$bad" -gt 0 ]; then
  for f in "$OUT"/fail*.log; do
    i="${f##*/fail}"; i="${i%.log}"
    if [ -f "$OUT/crash$i" ]; then c="crash"
    else
      st="$(grep -am1 '^FAIL ' "$f" | sed 's/ rc=.*//; s/^FAIL //')"
      er="$(grep -aA8 -m1 '^FAIL ' "$f" | grep -aoE 'no jd css link|posts [0-9]{3}|css [0-9]{3}|bad [1-9][0-9]*|Timeout::Error|ECONNREFUSED|ECONNRESET|EOFError|[A-Z][A-Za-z:]*Error' | head -1)"
      sl="$OUT/keep$i/logs/server.log"
      if grep -aq EADDRINUSE "$sl" 2>/dev/null; then er="$er (server: port in use)"
      elif [ -f "$sl" ] && [ ! -s "$sl" ] && [ -n "$er" ]; then er="$er (server: no output yet, foreign answer?)"; fi
      c="${st:-no FAIL step}: ${er:-?}"
    fi
    echo "$c|$i"
  done | sort | awk -F'|' '{n[$1]++; r[$1]=r[$1]" "$2} END {for (k in n) printf "  cause %-60s %3d  runs:%s\n", k, n[k], r[k]}'
fi
