# Ractor send(move: true): the sender's object becomes a Ractor::MovedObject (CRuby 4.0.9)
Warning[:experimental] = false
r = Ractor.new { Ractor.receive }
s = +"hello"
r.send(s, move: true)
p r.value
begin
  s.size
rescue Ractor::MovedError => e
  p e.class, e.message
end
begin
  s == 1
rescue Ractor::MovedError => e
  p e.message
end
p Ractor::MovedObject.ancestors.include?(BasicObject)
a = [1, [2, 3]]
r2 = Ractor.new { x = Ractor.receive; x << 4; x }
r2.send(a, move: true)
p r2.value
begin
  a.first
rescue Ractor::MovedError
  p :moved
end
f = "frozen".freeze
r3 = Ractor.new { Ractor.receive }
r3.send(f, move: true)
p r3.value, f
port = Ractor::Port.new
h = { k: +"v" }
port.send(h, move: true)
p port.receive
begin
  h[:k]
rescue Ractor::MovedError
  p :moved_hash
end
