# al3: nil/true/false#to_s shared frozen Strings; Symbol#start_with?/end_with? fast path
a = nil.to_s
p a, a.frozen?, a.encoding, a.equal?(nil.to_s), a.empty?
p true.to_s, true.to_s.frozen?, true.to_s.encoding, true.to_s.equal?(true.to_s)
p false.to_s, false.to_s.frozen?, false.to_s.encoding, false.to_s.equal?(false.to_s)
p((nil.to_s << "x" rescue $!.class))
b = +nil.to_s
b << "x"
p b, nil.to_s, "#{nil}|#{true}|#{false}", [nil, true, false].join(",")
p (nil.to_s + "é").encoding, (true.to_s + "é").encoding
p nil.to_s.dup.frozen?, nil.to_s.dup.encoding
p nil.inspect, true.inspect, false.inspect
s = :hello_world
p s.start_with?("hello"), s.start_with?("world"), s.end_with?("world"), s.end_with?("hello")
p s.start_with?("x", "hel"), s.end_with?("x", "rld"), s.start_with?, s.end_with?
p s.start_with?(""), s.end_with?("")
p s.start_with?(/h(el)/), $1
p :"héllo".start_with?("h"), :"héllo".end_with?("llo"), :"héllo".start_with?("hé")
p :abc.start_with?("a".b), :abc.end_with?("c".encode("US-ASCII"))
p((:abc.start_with?(1) rescue $!.class), (:abc.end_with?(nil) rescue $!.class))
o = Object.new
def o.to_str = "ab"
p :abc.start_with?(o), :xab.end_with?(o)
p((:abc.end_with?("c".encode("UTF-16LE")) rescue $!.class))
p :abc.start_with?("abcd"), :"".end_with?("a"), :"".start_with?("")
p :"name=".end_with?("="), :"name?".end_with?("?", "!")
