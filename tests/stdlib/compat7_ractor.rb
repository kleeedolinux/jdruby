# compat7: green Ractors (Ruby 4.0 API): new/value/join, send/receive, Port, select,
# copy semantics, RemoteError, ractor-local storage, monitor.
$stderr = $stdout
Warning[:experimental] = false
r = Ractor.new(1, 2) { |a, b| a + b }
p r.value
p Ractor.new { self.class }.value
p Ractor.new { Ractor.current == Ractor.main }.value, Ractor.current == Ractor.main, Ractor.main?

r = Ractor.new { Ractor.receive * 2 }
r.send(21)
p r.value

r = Ractor.new { [Ractor.receive, Ractor.receive] }
r << "a" << "b"
p r.value

s = +"mutable"
r = Ractor.new(s) { |x| x << "!"; x }
p r.value, s

h = { k: [1, 2] }
r = Ractor.new { Ractor.receive }
r.send(h)
v = r.value
p v, v.equal?(h), v[:k].equal?(h[:k])

frozen = Ractor.make_shareable({ a: ["x"] })
p Ractor.shareable?(frozen), frozen.frozen?, frozen[:a][0].frozen?
r = Ractor.new { Ractor.receive }
r.send(frozen)
p r.value.equal?(frozen)

require "stringio"
ERRF = "/tmp/compat7_ractor_err.#{$$}"; SAVED_ERR = STDERR.dup; STDERR.reopen(ERRF, "w")
r = Ractor.new { raise ArgumentError, "boom" }
begin
  r.value
rescue Ractor::RemoteError => e
  p e.message, e.cause.class, e.cause.message, e.ractor == r
  STDERR.reopen(SAVED_ERR); p File.read(ERRF).lines.first.to_s.sub(/0x[0-9a-f]+/, "")
end

port = Ractor::Port.new
Ractor.new(port) { |pt| pt << 10; pt << 20 }
p port.receive, port.receive
port.close
p port.closed?
begin
  port.receive
rescue Ractor::ClosedError => e
  p e.class
end

r1 = Ractor.new { sleep 0.05; :slow }
r2 = Ractor.new { :fast }
rr, val = Ractor.select(r1, r2)
p [rr == r2, val]
p r1.value

Ractor[:x] = 1
p Ractor.new { Ractor[:x] }.value, Ractor[:x]
p Ractor.store_if_absent(:y) { |k| k.to_s }

mp = Ractor::Port.new
r = Ractor.new { 1 }
r.monitor(mp)
p mp.receive
STDERR.reopen(ERRF, "w")
r = Ractor.new { raise "x" }
mp2 = Ractor::Port.new
r.monitor(mp2)
p mp2.receive
sleep 0.05
STDERR.reopen(SAVED_ERR); p File.read(ERRF).lines.first.to_s.sub(/0x[0-9a-f]+/, "")
File.delete(ERRF)

begin
  Ractor.new
rescue ArgumentError => e
  p e.message
end
p Ractor.new(name: "worker") { Ractor.current.name }.value
p Ractor.new { Ractor.count >= 2 }.value
p Ractor.new { Thread.new { Ractor.current == Ractor.main }.value }.value
rs = 4.times.map { |i| Ractor.new(i) { |n| (1..n * 1000).sum } }
p rs.map(&:value)
