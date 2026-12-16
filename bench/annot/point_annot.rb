# jdruby: typed
# Struct-like object built from typed Float parameters, annotated form
# (plain twin: point_plain.rb). Signatures cover parameters only (v0), so
# the ivars are typed through the constructor's checked parameters.
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Pt
  extend JDRuby::Annotations
  attr_reader :x, :y

  #: (Float, Float) -> void
  def initialize(x, y)
    @x = x
    @y = y
  end

  #: (Float, Float) -> Float
  def dist2(px, py)
    dx = @x - px
    dy = @y - py
    dx * dx + dy * dy
  end
end

#: (Integer) -> Float
def run(n)
  pts = Array.new(64) { |i| Pt.new(i * 0.5, i * 0.25) }
  s = 0.0
  i = 0
  while i < n
    s += pts[i & 63].dist2(1.0, 2.0)
    i += 1
  end
  s
end

p run(10_000_000)
