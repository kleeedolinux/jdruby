# redis (pure Ruby client): load + RESP command encoding; no server on the box, so connect
# must fail with CannotConnectError.
require "redis"
p Redis::VERSION.class
buf = RedisClient::RESP3.dump(["SET", "k", "v"])
p buf
r = Redis.new(host: "127.0.0.1", port: 1, timeout: 0.2)
begin
  r.ping
rescue => e
  p e.class.ancestors.include?(Redis::BaseConnectionError)
end
