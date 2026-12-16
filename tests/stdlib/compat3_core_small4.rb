# small core behaviours from ruby/spec (batch 4): pack buffer:, byteslice bounds, remainder by zero
def t
  yield
rescue Exception => e
  [e.class, e.message[0, 40]]
end
buf = +"   "
r = ["ABC"].pack("a*", buffer: buf)
p r.equal?(buf), buf, r.encoding
p t { [1].pack("C", buffer: []) }
p "abc".byteslice(3), "abc".byteslice(3, 1), "abc".byteslice(4), "abc".byteslice(3..)
p t { (2**70).remainder(0.0) }, t { 1.0.remainder(0.0) }, 5.remainder(2.0)
p 5.0.remainder(3), 7.remainder(-3)
