require "compat13_io"
require "stringio"
require "socket"

def outcome
  yield
rescue StandardError => error
  [error.class, error.message]
end

Dir.open(".") do |dir|
  p [nil, 7, Object.new, dir, StringIO.new, STDOUT, IO.allocate, File.allocate].map { |o| Compat13IO.type(o) }
end
io = IO.allocate
p [Compat13IO.status(io), outcome { Compat13IO.closed?(io) }, outcome { Compat13IO.open_file(io) }]
p outcome { Compat13IO.status("not an IO") }

IO.pipe do |r, w|
  p [Compat13IO.status(r), Compat13IO.status(w), Compat13IO.distinct?(r, w)]
  p [Compat13IO.open_file(r), Compat13IO.open_file(w)]
  p [Compat13IO.readable(r), outcome { Compat13IO.writable(r) }]
  p [Compat13IO.writable(w), outcome { Compat13IO.readable(w) }]
  state = Compat13IO.during(r) do |io|
    GC.start
    io.close
  end
  p state
  p [Compat13IO.status(r), Compat13IO.closed?(r), outcome { Compat13IO.open_file(r) }]
  p [outcome { Compat13IO.descriptor(r) }, outcome { Compat13IO.readable(r) }]
end

File.open(__FILE__) do |source|
  borrowed = IO.for_fd(source.fileno, autoclose: false).freeze
  p [Compat13IO.closed?(borrowed), Compat13IO.descriptor(borrowed) == source.fileno,
     outcome { Compat13IO.open_file(borrowed) }.first]
  wrapper = Struct.new(:fileno).new(source.fileno)
  p [Compat13IO.type(wrapper), Compat13IO.descriptor(wrapper) == source.fileno]
  duplicate = source.dup
  begin
    p Compat13IO.distinct?(source, duplicate)
    state = Compat13IO.during(duplicate) do |io|
      io.reopen(File::NULL, "w")
      GC.start
    end
    p state
    p [Compat13IO.open_file(source), Compat13IO.open_file(duplicate)]
    p Compat13IO.distinct?(source, duplicate)
  ensure
    duplicate.close
  end
end

# The native queries must not dispatch to an overridden Ruby method.
socket, peer = UNIXSocket.pair
begin
  fd = socket.fileno
  def socket.fileno = raise("Ruby fileno")
  def socket.closed? = raise("Ruby closed?")
  def socket.sync = raise("Ruby sync")
  p [Compat13IO.type(socket), Compat13IO.descriptor(socket) == fd]
  p [Compat13IO.status(socket), Compat13IO.open_file(socket)]
  socket.close
  p [Compat13IO.status(socket), Compat13IO.closed?(socket)]
ensure
  socket.close
  peer.close
end
