# frozen_string_literal: false
plain = "ruby"
p [plain.equal?(+plain), eval('s = "ruby"; s.equal?(+s)')]
sym = eval("# encoding: binary\n:il_était")
p [sym.to_s.bytes, sym.encoding.name]
p (:"#{(+"\xFF").force_encoding("UTF-8")}" rescue [$!.class, $!.message])
sjis = "{\x87]: 1}".force_encoding("sjis")
saved = Encoding.default_external
begin
  Encoding.default_external = Encoding::Windows_31J
  hash = eval(sjis)
  p [hash.keys.first.encoding.name, hash.inspect.bytes]
ensure
  Encoding.default_external = saved
end

class C13Case
  private
  def ===(v) = v == 5
end
guard = C13Case.new
p case 5
when guard then true
else false
end
obj = nil
seen = []
for obj&.field in [3, 5]
  seen << 1
end
begin
  raise "problem"
rescue RuntimeError => obj&.field
  seen << 2
end
p [seen, obj]
[0, 1, 2, 3] => [x, y,]
p [x, y]
class C13Parent
  KEY = 12
  private_constant :KEY
end
class C13Child < C13Parent
end
p (C13Child::KEY rescue [$!.class, $!.receiver.name])
def c13_singleton_scope(o)
  class << o
    X
  end
end
instances = [1, 2].map do |v|
  o = Object.new
  o.singleton_class.const_set(:X, v)
  o
end
p instances.map { |o| c13_singleton_scope(o) }
