# cg4: method inlining (jdruby-opt inline.rs). Every inlined body is guarded;
# these are the cases where the guard must miss or the frame must show.
class Pt
  attr_reader :x, :y
  def initialize(x, y) = (@x, @y = x, y)
  def +(o) = Pt.new(@x + o.x, @y + o.y)
  def len2 = @x * @x + @y * @y
  def where = caller(0, 2).map { |l| l.sub(/^.*?:/, "") }
  def boom(v) = @x + v
  def sum3(a, b, c) = a + b + c + @x
end

a = Pt.new(1, 2)
s = 0
i = 0
while i < 1000
  a = a + Pt.new(1, 1)
  s += a.len2
  i += 1
end
p [a.x, a.y, s]

# redefinition in the middle of a hot loop
r = []
i = 0
while i < 6
  r << Pt.new(i, 1).len2
  if i == 2
    class Pt
      def len2 = -1
    end
  end
  i += 1
end
p r

# subclass overriding, singleton method, prepend, method_missing
class Pt3 < Pt
  def sum3(a, b, c) = :sub
end
module Pre
  def sum3(a, b, c) = [:pre, super]
end
class Pt4 < Pt; end
q = Pt.new(5, 0)
def q.sum3(a, b, c) = :single
class Ghost
  def method_missing(n, *a) = [:mm, n, a]
  def respond_to_missing?(*) = true
end
objs = [Pt.new(1, 0), Pt3.new(1, 0), q, Ghost.new, Pt4.new(2, 0)]
3.times do |k|
  Pt4.prepend(Pre) if k == 1
  objs.each { |o| p o.sum3(1, 2, 3) }
end

# exceptions raised inside inlined code: same backtrace as a real call
def go(pt, v) = pt.boom(v)
[1, nil].each do |v|
  begin
    p go(Pt.new(1, 1), v)
  rescue TypeError => e
    p e.class, e.message
    puts e.backtrace.first(3).map { |l| l.sub(/^.*?:/, "") }
  end
end
puts Pt.new(0, 0).where

# private method called with an explicit receiver must still raise
class Priv
  def get = secret
  private def secret = 42
end
pv = Priv.new
p pv.get
begin
  pv.secret
rescue NoMethodError => e
  p e.message
end

# constructor with a non-plain allocator / redefined new / initialize
class Wrap < Pt; end
class Wrap2 < Array; end
p Wrap.new(1, 2).x, Wrap2.new(1, 2)
class Pt
  def self.new(*a) = :custom_new
end
p Pt.new(1, 2)
