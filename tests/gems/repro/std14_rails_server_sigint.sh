#!/usr/bin/env bash
# `rails server` (puma) must stop gracefully on SIGINT/SIGTERM (puma's traps), not die with the
# default action. Uses perf1's app (~/perf1/apps/jd/app).
#   bash tests/gems/repro/std14_rails_server_sigint.sh <jdruby> [INT|TERM]
JD="${1:?jdruby}"; SIG="${2:-INT}"; PORT=$((3900 + $$ % 90))
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$HOME/jdruby/std14/lib:$HOME/jdruby/stdlib-4.0"
B=$(mktemp -d); ln -sf "$JD" "$B/jdruby"; export PATH="$B:$PATH"
cd "$HOME/perf1/apps/jd/app" || exit 2
rm -f tmp/pids/server.pid
"$JD" bin/rails server -p "$PORT" -b 127.0.0.1 > /tmp/std14_srv.log 2>&1 &
P=$!
for i in $(seq 1 60); do curl -s -o /dev/null "http://127.0.0.1:$PORT/up" && break; sleep 1; done
kill -"$SIG" "$P"
for i in $(seq 1 20); do kill -0 "$P" 2>/dev/null || break; sleep 0.5; done
kill -0 "$P" 2>/dev/null && { echo "still running after SIG$SIG"; kill -9 "$P"; }
wait "$P"; rc=$?
echo "rc=$rc"; grep -E "Gracefully|Goodbye|Exiting|stopping" /tmp/std14_srv.log | head -3
rm -rf "$B"
