# Hash#[]= with an unfrozen String-subclass key stores a frozen copy of the same class
class TP < String
  def to_param = "#{self}-1"
end
k = TP.new("custom")
h = { k => 1 }
h[TP.new("b")] = 2
h.store(TP.new("c"), 3)
p h.keys.map(&:class), h.keys.map(&:frozen?), h.keys.map(&:to_param)
p h.keys[0].equal?(k)
s = +"plain"
h2 = { s => 1 }
p h2.keys[0].frozen?, h2.keys[0].equal?(s), s.frozen?
f = TP.new("f").freeze
p({ f => 1 }.keys[0].equal?(f))
