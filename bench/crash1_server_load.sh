#!/usr/bin/env bash
# crash1: one server boot + short mixed GET/POST load on a copy of a prepared
# Rails app (as tools/gem_rails_app.sh's last steps). Exit 3 if the server
# answered any 500 (prints the errors), 4 if it never came up.
#   bash bench/crash1_server_load.sh <prepared app dir> <load.rb> <port> [secs]
# Use as a campaign scenario:
#   bash tools/crash_campaign.sh "cmd:bash $ROOT/bench/crash1_server_load.sh $APP $APP/../logs/load.rb \$PORT 8" 200 6
set -u
SRC="$1"; LOADRB="$2"; PORT="$3"; SECS="${4:-8}"
CLIENT="${CLIENT:-$HOME/jdruby/ref/bin/ruby}"
W="${W:-$(mktemp -d)}"
cp -r "$SRC" "$W/app" || exit 2
rm -rf "$W/app/tmp/pids" "$W/app/log"/*.log
( cd "$W/app" && exec jdruby bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$W/server.log" 2>&1 < /dev/null &
SP=$!
up=0
for i in $(seq 120); do
  if "$CLIENT" -rnet/http -e "exit(Net::HTTP.get_response(URI('http://127.0.0.1:$PORT/posts')).code.to_i < 600 ? 0 : 1)" 2>/dev/null; then up=1; break; fi
  kill -0 $SP 2>/dev/null || break
  sleep 0.5
done
rc=0
if [ $up = 1 ]; then
  "$CLIENT" "$LOADRB" "$PORT" "$SECS" > "$W/load.out" 2>&1
  cat "$W/load.out"
else
  rc=4
fi
kill $SP 2>/dev/null; wait $SP 2>/dev/null
src=$?
if grep -q "500 Internal Server Error" "$W/server.log"; then
  grep -B2 -A12 "500 Internal Server Error" "$W/server.log" | head -60
  rc=3
fi
grep -E "fatal signal|panicked at|JDGC" "$W/server.log" && rc=5
[ $rc = 4 ] && tail -30 "$W/server.log"
echo "server rc=$src"
exit $rc
