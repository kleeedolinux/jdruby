# compat9 gem smoke: redis-client against a tiny fake RESP3 server (no redis-server on the box)
require "redis-client"
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
store = {}
th = Thread.new do
  c = srv.accept
  loop do
    line = c.gets or break
    n = line[1..].to_i
    args = Array.new(n) { c.gets; c.gets.chomp }
    cmd = args.shift.upcase
    case cmd
    when "HELLO" then c.write "%1\r\n+server\r\n+fake\r\n"
    when "PING" then c.write "+PONG\r\n"
    when "SET" then store[args[0]] = args[1]; c.write "+OK\r\n"
    when "GET" then v = store[args[0]]; c.write(v ? "$#{v.bytesize}\r\n#{v}\r\n" : "_\r\n")
    when "INCR" then store[args[0]] = (store[args[0]].to_i + 1).to_s; c.write ":#{store[args[0]]}\r\n"
    else c.write "-ERR unknown #{cmd}\r\n"
    end
  end
end
r = RedisClient.new(host: "127.0.0.1", port: port, protocol: 3)
p r.call("PING"), r.call("SET", "k", "v"), r.call("GET", "k"), r.call("GET", "x"), r.call("INCR", "n"), r.call("INCR", "n")
p r.pipelined { |pl| pl.call("SET", "a", 1); pl.call("GET", "a") }
begin
  r.call("NOPE")
rescue RedisClient::CommandError => e
  p e.class, e.message.sub(/:\d+\)/, ":PORT)")
end
r.close
