# A full socket must make the first handshake wait for writing. It must
# resume at that write after the peer drains the socket.
require "socket"
require "openssl"

io, peer = UNIXSocket.pair
begin
  ssl = OpenSSL::SSL::SSLSocket.new(io)
  ssl.hostname = "localhost"
  bytes = "x".b * 65536
  queued = 0
  256.times do
    n = io.write_nonblock(bytes, exception: false)
    break if n == :wait_writable
    queued += n
  end
  p [:blocked, ssl.connect_nonblock(exception: false)]
  begin
    ssl.connect_nonblock
  rescue IO::WaitWritable
    p :wait_writable
  end

  while queued > 0
    chunk = peer.read_nonblock([65536, queued].min)
    queued -= chunk.bytesize
  end
  p [:resumed, ssl.connect_nonblock(exception: false)]
  p [:hello, peer.read_nonblock(5).bytesize]
  ssl.close
  p [:underlying_io, io.closed?]
ensure
  io.close unless io.closed?
  peer.close
end
