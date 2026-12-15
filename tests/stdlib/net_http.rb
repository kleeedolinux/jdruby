require "net/http"
require "socket"
require "uri"

server = TCPServer.new("127.0.0.1", 0)
port = server.addr[1]
log = []
srv = Thread.new do
  loop do
    c = (server.accept rescue break)
    begin
      while (line = c.gets)
        req = line.chomp
        headers = {}
        while (h = c.gets) && h != "\r\n"
          k, v = h.chomp.split(": ", 2)
          headers[k.downcase] = v
        end
        body = headers["content-length"] ? c.read(headers["content-length"].to_i) : nil
        log << [req, headers["host"], headers["x-test"], body]
        if req.start_with?("GET /chunked")
          c.write "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/plain\r\n\r\n"
          c.write "5\r\nhello\r\n7\r\n, world\r\n0\r\n\r\n"
        elsif req.start_with?("GET /missing")
          c.write "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found"
        elsif req.start_with?("GET /redirect")
          c.write "HTTP/1.1 302 Found\r\nLocation: /\r\nContent-Length: 0\r\n\r\n"
        else
          out = "you said #{req} #{body}"
          c.write "HTTP/1.1 200 OK\r\nContent-Length: #{out.bytesize}\r\nX-Server: jd\r\nContent-Type: text/plain\r\n\r\n#{out}"
        end
        break if headers["connection"] == "close"
      end
    rescue IOError, Errno::ECONNRESET, Errno::EPIPE
    ensure
      c.close rescue nil
    end
  end
end

uri = URI("http://127.0.0.1:#{port}/hello?x=1")
p Net::HTTP.get(uri)
res = Net::HTTP.get_response(uri)
p res.class, res.code, res.message, res["x-server"], res.content_type, res.body, res.content_length
p Net::HTTP.post_form(URI("http://127.0.0.1:#{port}/form"), "a" => "1", "b" => "x y").body
Net::HTTP.start("127.0.0.1", port) do |http|
  r1 = http.get("/one", "X-Test" => "yes")
  r2 = http.request(Net::HTTP::Post.new("/two").tap { |q| q.body = "data"; q.content_type = "text/plain" })
  r3 = http.get("/chunked")
  r4 = http.get("/missing")
  r5 = http.head("/head")
  p r1.body, r2.body, r3.body, r3["transfer-encoding"], r4.code, r4.class, r4.body, r5.body, r5.code
  p http.started?, http.address, http.port == port
end
r = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/redirect"))
p r.code, r["location"], r.is_a?(Net::HTTPRedirection)
p log.map { |l| l[0] }.size, log.first[1] == "127.0.0.1:#{port}", log.find { |l| l[2] }&.at(2), log.find { |l| l[0].include?("/two") }[3]
begin
  Net::HTTP.start("127.0.0.1", 1) { }
rescue => e
  p e.class
end
server.close
srv.join
