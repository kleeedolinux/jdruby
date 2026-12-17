#!/usr/bin/env bash
# compat11: redis-client / redis / sidekiq against a real redis-server built from source in
# ~/compat11w/redis-src (no sudo), port 28501; the server is stopped at the end.
# CRuby side: ~/cmp1 (the ref build has no openssl, which redis-client requires).
#   bash tools/compat11_redis_smoke.sh [jdruby binary]
JD=${1:-$CARGO_TARGET_DIR/release/jdruby}
RS=~/compat11w/redis-src/redis-stable/src/redis-server
P=28501
D=$(mktemp -d /tmp/compat11_redis.XXXX)
$RS --port $P --save '' --appendonly no --dir "$D" --daemonize no > "$D/server.log" 2>&1 &
SP=$!
for i in $(seq 1 50); do (echo > /dev/tcp/127.0.0.1/$P) 2>/dev/null && break; sleep 0.1; done
CODE='
gem "redis-client", "0.31.0"; require "redis-client"; require "redis"; require "sidekiq"; require "sidekiq/api"
c = RedisClient.config(host: "127.0.0.1", port: 28501).new_client
p c.call("PING"), c.call("SET", "k", "v"), c.call("GET", "k"), c.call("INCR", "n"), c.call("INCR", "n")
p c.pipelined { |pl| pl.call("SET", "a", "1"); pl.call("GET", "a"); pl.call("DEL", "a", "k", "n") }
p c.multi { |tx| tx.call("INCR", "x"); tx.call("INCRBY", "x", 5) }
r = Redis.new(host: "127.0.0.1", port: 28501)
r.hset("h", "f", "1"); p r.hgetall("h"), r.lpush("l", %w[a b c]), r.lrange("l", 0, -1), r.del("h", "l", "x")
Sidekiq.configure_client { |cfg| cfg.redis = { url: "redis://127.0.0.1:28501/0" } }
class C11Job; include Sidekiq::Job; def perform(a) = a; end
jid = C11Job.perform_async(1)
q = Sidekiq::Queue.new("default")
p jid.size, q.size, q.first&.klass, q.first&.args
q.clear; p q.size
c.call("FLUSHALL")
'
echo "pipe size: $(python3 -c 'import os,fcntl; r,w=os.pipe(); print(fcntl.fcntl(w,1032))')"
for who in cruby jdruby; do
  if [ $who = cruby ]; then B=~/cmp1/ruby/bin/ruby; else B=$JD; fi
  GEM_HOME=~/compat9w/gems GEM_PATH=~/compat9w/gems timeout 120 $B -e "$CODE" 2>&1 | grep -avE "connecting to Redis|^Ignoring .* extensions are not built" > "$D/$who.txt"
  echo "== $who rc=$?"; cat "$D/$who.txt"
done
cmp -s "$D/cruby.txt" "$D/jdruby.txt" && echo "SAME" || { echo "DIFF"; diff "$D/cruby.txt" "$D/jdruby.txt" | head -10; }
kill $SP 2>/dev/null; wait $SP 2>/dev/null
rm -rf "$D"
