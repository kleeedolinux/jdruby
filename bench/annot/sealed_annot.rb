# jdruby: typed
# Method calls on a sealed class with typed signatures, annotated form
# (plain twin: sealed_plain.rb).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Vec2
  extend JDRuby::Annotations
  attr_reader :x, :y

  #: (Integer, Integer) -> void
  def initialize(x, y)
    @x = x
    @y = y
  end

  #: (Vec2) -> Integer
  final def dot(o) = @x * o.x + @y * o.y

  #: (Integer) -> Integer
  final def scaled_x(k) = @x * k

  sealed!
end

def bench(n)
  a = Vec2.new(3, 4)
  b = Vec2.new(5, 6)
  s = 0
  i = 0
  while i < n
    s += a.dot(b) + a.scaled_x(i & 7)
    i += 1
  end
  s
end

p bench(20_000_000)
