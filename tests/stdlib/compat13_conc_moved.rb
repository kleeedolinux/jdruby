Warning[:experimental] = false
def convert
  yield
rescue TypeError => e
  [e.class, e.message]
end

port = Ractor::Port.new
a = [1]
s = +"hello"
h = {x: 3}
port.send([a, s, h], move: true)
p port.receive
GC.start
p convert { [].concat(a) }
p convert { (+"").replace(s) }
p convert { {}.merge(h) }
p [Array.try_convert(a), String.try_convert(s), Hash.try_convert(h)]
p [a, s, h].map { |v| [Ractor::MovedObject === v, Ractor.shareable?(v)] }

# A second graph can still refer to a previously moved object.
v = +"v"
one = {key: v}
two = [+"another", v]
port.send(one, move: true)
p port.receive[:key]
port.send(two, move: true)
other = port.receive
p [other.first, Ractor::MovedObject === other.last]
begin
  other.last.to_s
rescue Ractor::MovedError => e
  p [e.class, e.message]
end
port.send([a, s, h])
p port.receive.map { |v| Ractor::MovedObject === v }
