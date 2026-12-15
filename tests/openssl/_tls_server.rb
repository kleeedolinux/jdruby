# TLS server for _cross.sh: prints its port, serves ARGV[0] (default 2) requests, exits.
require "openssl"
require "socket"
require_relative "_fixtures"
ctx = OpenSSL::SSL::SSLContext.new
ctx.cert = OpenSSL::X509::Certificate.new(ARGV[1] == "rsa" ? RSA_LEAF_PEM : LEAF_PEM)
ctx.key = OpenSSL::PKey.read(ARGV[1] == "rsa" ? RSA2048_PEM : EC384_PEM)
ctx.extra_chain_cert = [OpenSSL::X509::Certificate.new(CA_PEM)]
tcp = TCPServer.new("127.0.0.1", 0)
srv = OpenSSL::SSL::SSLServer.new(tcp, ctx)
$stdout.puts tcp.addr[1]
$stdout.flush
(ARGV[0] || 2).to_i.times do
  s = srv.accept
  req = +""
  while (l = s.gets) && l != "\r\n"
    req << l
  end
  body = "served #{req.lines.first.split[1]} by #{defined?(JDTLS) ? "jdruby" : "cruby"}"
  s.write "HTTP/1.1 200 OK\r\nContent-Length: #{body.bytesize}\r\nConnection: close\r\n\r\n#{body}"
  s.close
end
