# jdruby: typed
# Polymorphic receiver (two classes at one call site), annotated form
# (plain twin: poly_plain.rb).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Sq
  extend JDRuby::Annotations
  #: (Integer) -> void
  def initialize(s) = @s = s
  #: (Integer) -> Integer
  final def area(k) = @s * @s * k
  sealed!
end

class Rect
  extend JDRuby::Annotations
  #: (Integer, Integer) -> void
  def initialize(w, h)
    @w = w
    @h = h
  end
  #: (Integer) -> Integer
  final def area(k) = @w * @h * k
  sealed!
end

def bench(n)
  shapes = [Sq.new(3), Rect.new(2, 5)]
  s = 0
  i = 0
  while i < n
    s += shapes[i & 1].area(i & 3)
    i += 1
  end
  s
end

p bench(10_000_000)
