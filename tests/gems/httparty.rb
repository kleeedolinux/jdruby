# httparty against an in-process TCP server (no network)
require "httparty"
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
t = Thread.new do
  s = srv.accept
  while (l = s.gets) && l != "\r\n"; end
  body = '{"ok":true,"n":[1,2]}'
  s.write "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: #{body.bytesize}\r\nConnection: close\r\n\r\n#{body}"
  s.close
end
r = HTTParty.get("http://127.0.0.1:#{port}/j")
p r.code, r.parsed_response
t.join
