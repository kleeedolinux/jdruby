# After a TLS 1.2 handshake the client's socket has nothing pending in the kernel
# (nio4r ssl_socket_spec "selects readable when the other end closes").
require "socket"
require "openssl"

key = OpenSSL::PKey::RSA.new(2048)
name = OpenSSL::X509::Name.new([%w[CN 127.0.0.1]])
cert = OpenSSL::X509::Certificate.new
cert.version = 2
cert.serial = 1
cert.issuer = name
cert.subject = name
cert.not_before = Time.now
cert.not_after = Time.now + 3600
cert.public_key = key.public_key
cert.sign(key, OpenSSL::Digest::SHA256.new)

[OpenSSL::SSL::TLS1_2_VERSION, OpenSSL::SSL::TLS1_3_VERSION].each do |ver|
  ctx = OpenSSL::SSL::SSLContext.new
  ctx.cert = cert
  ctx.key = key
  ctx.min_version = ver
  ctx.max_version = ver
  server = TCPServer.new("127.0.0.1", 0)
  client = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
  peer = server.accept
  ssl_peer = OpenSSL::SSL::SSLSocket.new(peer, ctx)
  ssl_peer.sync_close = true
  ssl_client = OpenSSL::SSL::SSLSocket.new(client)
  ssl_client.sync_close = true
  t = Thread.new { ssl_client.connect }
  ssl_peer.accept
  t.join
  p ssl_client.ssl_version
  p ssl_client.cipher
  sleep 0.1
  raw = IO.for_fd(client.fileno, autoclose: false)
  if ver == OpenSSL::SSL::TLS1_2_VERSION
    p IO.select([raw], nil, nil, 0)
  end
  ssl_peer << "hi"
  ssl_peer.flush
  # application data sent right after the handshake stays in the kernel (record-sized reads)
  p IO.select([raw], nil, nil, 5)&.first&.size
  p ssl_client.readpartial(10)
  ssl_peer << "x" * 40_000
  ssl_peer.flush
  got = +""
  got << ssl_client.readpartial(100_000) while got.size < 40_000
  p got.size
  ssl_peer.close
  p ssl_client.read
  ssl_client.close
  server.close
end
