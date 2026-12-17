# al3: 'lit'.freeze / -'lit' use the interned frozen literal
a = 'abc'.freeze
b = 'abc'.freeze
p a, a.frozen?, a.equal?(b), a.encoding
c = -'abc'
p c.frozen?, c.equal?(a), (-'abc').equal?(-'abc')
p "x\xff".freeze.encoding, "x\xff".freeze.valid_encoding?, "あ".freeze.encoding
p((a << "d" rescue $!.class))
d = 'abc'.freeze.dup
d << "d"
p d, a
p 'abc'.freeze.equal?('abc'), 'abc'.equal?('abc')
p "#{1}x".freeze.frozen?
s = 'q'.freeze
h = { s => 1 }
p h.keys.first.equal?(s)
def f = 'in method'.freeze
p f.equal?(f)
p ['<div>'.freeze, '</div>'.freeze].join
dyn = "this string is " + "frozen"
p (-dyn).equal?("this string is frozen".freeze), (-dyn).equal?(-"this string is frozen")
dyn2 = "never " + "seen"
f2 = -dyn2
p f2.equal?("never seen".freeze), f2.frozen?, f2.equal?(dyn2)
e1 = -("abc".encode("UTF-16LE"))
p e1.encoding, e1.equal?(-("abc".encode("UTF-16LE"))), (-"abc".b).encoding, (-"abc".b).equal?(-"abc")
sym_s = :symstr.to_s
p (-sym_s).equal?("symstr".freeze), sym_s.frozen?
buf = +''
3.times { buf << '<p>'.freeze << 'x' << '</p>'.freeze }
p buf
p 'abc'&.freeze
p 'abc'.freeze(&nil) rescue p $!.class
class String
  alias_method :orig_freeze, :freeze
  def freeze
    $seen = (+"seen ") << self
    orig_freeze
  end
end
p 'zz'.freeze, $seen
class String
  alias_method :freeze, :orig_freeze
end
p 'zz2'.freeze.frozen?
