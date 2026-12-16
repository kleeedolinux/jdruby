# cg19: `jdruby build --gem rack --gem msgpack`: a pure-Ruby gem (rack) and
# a C-extension gem (msgpack, its .so embedded and extracted on require).
# A tiny Rack app served over a TCPServer loop, called once from a client.
require "rack"
require "rack/mock_request"
require "msgpack"
require "socket"

app = Rack::Builder.new do
  use Rack::ContentLength
  run ->(env) { [200, { "content-type" => "text/plain" }, ["hi #{Rack::Request.new(env).params['n']}"]] }
end.to_app

r = Rack::MockRequest.new(Rack::Lint.new(app)).get("/?n=1")
puts r.status, r.body, r.headers["content-length"]

server = TCPServer.new("127.0.0.1", 0)
port = server.addr[1]
t = Thread.new do
  c = server.accept
  line = c.gets
  loop { l = c.gets; break if l.nil? || l == "\r\n" }
  path, query = line.split(" ")[1].split("?")
  env = { "REQUEST_METHOD" => "GET", "PATH_INFO" => path, "QUERY_STRING" => query.to_s,
          "SERVER_NAME" => "x", "SERVER_PORT" => port.to_s, "rack.input" => StringIO.new, "rack.url_scheme" => "http" }
  st, hd, body = app.call(env)
  c.write "HTTP/1.1 #{st} OK\r\n" + hd.map { |k, v| "#{k}: #{v}\r\n" }.join + "\r\n"
  body.each { |b| c.write b }
  c.close
end
s = TCPSocket.new("127.0.0.1", port)
s.write "GET /x?n=2 HTTP/1.1\r\nHost: x\r\n\r\n"
puts s.read.split("\r\n\r\n", 2).last
t.join

packed = { "a" => [1, 2.5, nil, "s"] }.to_msgpack
puts packed.bytesize, MessagePack.unpack(packed).inspect
