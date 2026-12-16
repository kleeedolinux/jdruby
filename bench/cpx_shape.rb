# cpx: small methods shaped like Rails code, to inspect the tier-2 machine code
# (JDRUBY_JIT_DUMP_OBJ) and count instructions per call (perf stat).
class Attr
  attr_reader :name, :value
  def initialize(name, value)
    @name = name
    @value = value
  end

  def present?
    !@value.nil?
  end

  def cast(type)
    type.convert(@value)
  end
end

class Type
  def convert(v)
    v.to_s
  end
end

class Record
  def initialize
    @attrs = {}
    @type = Type.new
  end

  def write(name, value)
    @attrs[name] = Attr.new(name, value)
  end

  def read(name)
    a = @attrs[name]
    a && a.present? ? a.cast(@type) : nil
  end

  def each_attr
    @attrs.each_value { |a| yield a.name, a.value }
  end

  def opts(a, b = 2, *rest, k: 1, **kw)
    a + b + k + rest.size + kw.size
  end
end

r = Record.new
r.write(:id, 1)
r.write(:title, "x")
n = (ARGV[0] || 300_000).to_i
s = 0
i = 0
while i < n
  s += r.read(:id).size
  s += r.read(:title).size
  r.each_attr { |k, v| s += 1 }
  s += r.opts(1, k: 2)
  i += 1
end
p s
