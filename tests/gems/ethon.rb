# ethon (libcurl over ffi; jdruby's built-in FFI via default gem ffi-1.17.99): GET against a
# local one-shot HTTP server. The server runs in a forked child: curl_easy_perform blocks
# in C, and jdruby's threads are green, so an in-process server thread could not answer.
require "ethon"
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
pid = fork do
  c = srv.accept
  while (l = c.gets) && l != "\r\n"; end
  c.write("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
  c.close
  exit!(0)
end
srv.close
e = Ethon::Easy.new(url: "http://127.0.0.1:#{port}/x", timeout: 10)
e.perform
Process.wait(pid)
p [Ethon::Curl.version.split.first, e.response_code, e.response_body, e.return_code]
