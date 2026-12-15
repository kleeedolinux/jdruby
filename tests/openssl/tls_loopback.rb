# Differential: TLS server (SSLServer + SSLContext with cert/key) and Net::HTTP https client
# in one process, verifying the server against a private CA.
require "openssl"
require "socket"
require "net/http"
require_relative "_fixtures"

ca = OpenSSL::X509::Certificate.new(CA_PEM)
leaf = OpenSSL::X509::Certificate.new(LEAF_PEM)
key = OpenSSL::PKey.read(EC384_PEM)

ctx = OpenSSL::SSL::SSLContext.new
ctx.cert = leaf
ctx.key = key
ctx.extra_chain_cert = [ca]
tcp = TCPServer.new("127.0.0.1", 0)
port = tcp.addr[1]
srv = OpenSSL::SSL::SSLServer.new(tcp, ctx)

th = Thread.new do
  3.times do
    s = srv.accept
    req = +""
    while (l = s.gets) && l != "\r\n"
      req << l
    end
    body = "hello #{req.lines.first.split[1]} over #{s.ssl_version}"
    s.write "HTTP/1.1 200 OK\r\nContent-Length: #{body.bytesize}\r\nConnection: close\r\n\r\n#{body}"
    s.close
  rescue => e
    puts "server: #{e.class}"
    s&.close rescue nil
  end
end

store = OpenSSL::X509::Store.new
store.add_cert(ca)
http = Net::HTTP.new("localhost", port)
http.use_ssl = true
http.verify_mode = OpenSSL::SSL::VERIFY_PEER
http.cert_store = store
r = http.get("/a")
p r.code, r.body
http2 = Net::HTTP.new("localhost", port)
http2.use_ssl = true
http2.verify_mode = OpenSSL::SSL::VERIFY_NONE
r = http2.start { |h| [h.get("/b").body, h.peer_cert.subject.to_s] }
p r

# raw SSLSocket client: peer chain, untrusted -> verify failure
sock = TCPSocket.new("127.0.0.1", port)
cctx = OpenSSL::SSL::SSLContext.new
cctx.verify_mode = OpenSSL::SSL::VERIFY_PEER
c = OpenSSL::SSL::SSLSocket.new(sock, cctx)
c.hostname = "localhost"
begin
  c.connect
  p :connected_unexpectedly
rescue OpenSSL::SSL::SSLError => e
  p :verify_failed
end
sock.close
th.join(5)

# buffered data: after gets, sysread/readpartial/read_nonblock must serve the rest of the record
tcp2 = TCPServer.new("127.0.0.1", 0)
srv2 = OpenSSL::SSL::SSLServer.new(tcp2, ctx)
th2 = Thread.new do
  s = srv2.accept
  s.write "line1\nABCDEFGHIJ"
  s.gets
  s.close
rescue => e
  puts "server2: #{e.class}"
end
sock = TCPSocket.new("127.0.0.1", tcp2.addr[1])
cctx = OpenSSL::SSL::SSLContext.new
cctx.cert_store = store
cctx.verify_mode = OpenSSL::SSL::VERIFY_PEER
c = OpenSSL::SSL::SSLSocket.new(sock, cctx)
c.hostname = "localhost"
c.sync_close = true
c.connect
p c.gets
p c.readpartial(3), c.readpartial(3) # (CRuby's sysread bypasses the gets buffer; not compared)
got = +""
while got.size < 4
  begin
    got << c.read_nonblock(4 - got.size)
  rescue IO::WaitReadable
    IO.select([c], nil, nil, 2) or break
  end
end
p got
c.puts "bye"
c.close
th2.join(5)
