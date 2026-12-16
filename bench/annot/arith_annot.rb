# jdruby: typed
# Typed arithmetic kernel, annotated form (plain twin: arith_plain.rb).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Kernel1
  extend JDRuby::Annotations

  #: (Integer, Integer) -> Integer
  def mix(a, b) = (a * 31 + b) & 0xffff

  #: (Float, Float) -> Float
  def axpy(x, y) = x * 1.5 + y

  #: (Integer) -> Integer
  def run(n)
    acc = 0
    f = 0.0
    i = 0
    while i < n
      acc = mix(acc, i)
      f = axpy(f, 0.25) * 0.5
      i += 1
    end
    acc + f.to_i
  end
end

p Kernel1.new.run(20_000_000)
