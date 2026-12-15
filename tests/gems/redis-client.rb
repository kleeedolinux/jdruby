# redis-client against a tiny RESP2 stub server written here (SET/GET/INCR/PING/HELLO)
require "redis-client"
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
db = {}
Thread.new do
  loop do
    c = srv.accept
    Thread.new(c) do |s|
      while (line = s.gets)
        n = line[1..].to_i
        args = Array.new(n) { len = s.gets[1..].to_i; v = s.read(len); s.read(2); v }
        case args[0].upcase
        when "HELLO" then s.write("-ERR unknown command 'HELLO'\r\n")
        when "PING" then s.write("+PONG\r\n")
        when "SET" then db[args[1]] = args[2]; s.write("+OK\r\n")
        when "GET" then v = db[args[1]]; s.write(v ? "$#{v.bytesize}\r\n#{v}\r\n" : "$-1\r\n")
        when "INCR" then db[args[1]] = (db[args[1]].to_i + 1).to_s; s.write(":#{db[args[1]]}\r\n")
        else s.write("+OK\r\n")
        end
      end
    end
  end
end
r = RedisClient.config(host: "127.0.0.1", port: port, protocol: 2).new_client
p r.call("PING"), r.call("SET", "k", "v"), r.call("GET", "k"), r.call("GET", "nope")
p r.call("INCR", "n"), r.call("INCR", "n")
p r.pipelined { |pl| pl.call("GET", "k"); pl.call("INCR", "n") }
require "connection_pool"
pool = ConnectionPool.new(size: 2, timeout: 1) { RedisClient.config(host: "127.0.0.1", port: port, protocol: 2).new_client }
p 4.times.map { |i| Thread.new { pool.with { |c| c.call("INCR", "m") } } }.map(&:value).sort
