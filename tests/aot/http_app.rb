# cg18: small Rack-style HTTP server for the AOT measurements: a Rack app
# lambda behind a TCPServer, 200 keep-alive-free requests from a client thread.
require "socket"

app = ->(env) { [200, { "content-type" => "text/plain" }, ["hi #{env["PATH_INFO"]} #{env["QUERY_STRING"]}"]] }

def serve(app, sock)
  line = sock.gets or return
  meth, target, = line.split(" ")
  path, query = target.split("?", 2)
  while (h = sock.gets) && h != "\r\n"; end
  status, headers, body = app.call("REQUEST_METHOD" => meth, "PATH_INFO" => path, "QUERY_STRING" => query.to_s)
  text = body.join
  sock.write("HTTP/1.1 #{status} OK\r\n")
  headers.merge("content-length" => text.bytesize.to_s, "connection" => "close").each { |k, v| sock.write("#{k}: #{v}\r\n") }
  sock.write("\r\n#{text}")
ensure
  sock.close
end

srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
n = 200
th = Thread.new { n.times { serve(app, srv.accept) } }
bytes = 0
last = nil
n.times do |i|
  c = TCPSocket.new("127.0.0.1", port)
  c.write("GET /p#{i % 5}?q=#{i} HTTP/1.1\r\nHost: x\r\n\r\n")
  r = c.read
  c.close
  bytes += r.bytesize
  last = r.split("\r\n\r\n", 2)[1]
end
th.join
srv.close
p [bytes, last]
