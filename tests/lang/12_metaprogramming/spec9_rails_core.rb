# spec9: Rails-relevant core semantics (repros from tests/gems/repro)
# 1) prepend_features override + prepended hook
m = Module.new do
  def self.prepend_features(base) = (base.instance_variable_set(:@pf, true); super)
  def self.prepended(base) = base.instance_variable_set(:@pp, true)
end
c = Class.new
c.prepend(m)
p c.instance_variable_get(:@pf), c.instance_variable_get(:@pp), c.ancestors.first == m

# 2) Enumerable methods of a Hash subclass go through an overridden #each
hc = Class.new(Hash) do
  def each(&b)
    { one: 1, two: 2, three: 3 }.each(&b)
    self
  end
end
h = hc.new
h[:x] = 0
p h.count, h.to_a, h.entries, h.map { |k, _| k }, h.size
p({ a: 1, b: 2 }.count, { a: 1 }.entries, { a: 1 }.map { |k, v| [v, k] })

# 3) Regexp from a single-byte (Windows-1252 / ISO-8859-1) source with high bytes
shy = "­".encode("Windows-1252")
pat = ["[^ \t#{shy}-]+#{shy}", "[^ \t#{shy}-]+", shy].map { |x| x.encode("Windows-1252") }.join("|")
r = Regexp.new(pat)
p r.encoding, r.source.bytesize, r.source.encoding
s = "hy\xADphen word".dup.force_encoding("Windows-1252")
p s.scan(r).map(&:bytesize)
l = Regexp.new("[\xE9]".dup.force_encoding("ISO-8859-1"))
p l.match?("caf\xE9".dup.force_encoding("ISO-8859-1")), l.encoding
p("caf\xE9 x".dup.force_encoding("ISO-8859-1") =~ l)

# 4) Proc#==
pr = proc { 1 }
p pr == pr, pr == pr.dup, pr == proc { 1 }, pr.eql?(pr.clone)
la = lambda { 2 }
p la == la.dup, la == proc(&la)
p proc(&la).equal?(la), pr.dup.class, Class.new(Proc).new { }.dup.class.superclass

# 5) IO#putc: #to_int argument, output through a dynamic #write
o = Object.new
def o.to_int = 65
w = $stdout.dup
def w.write(*s) = (STDOUT.print("[", *s, "]"); s.sum(&:bytesize))
w.putc(o)
w.putc("xyz")
$stdout.putc(66)
puts
