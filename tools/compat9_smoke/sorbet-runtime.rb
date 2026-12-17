# compat9 gem smoke: sorbet-runtime sigs, T::Struct, T::Enum, runtime type errors
require "sorbet-runtime"
class S9
  extend T::Sig
  sig { params(a: Integer, b: T.nilable(String)).returns(String) }
  def f(a, b = nil) = "#{a}#{b}"
  sig { params(xs: T::Array[Integer]).returns(Integer) }
  def sum(xs) = xs.sum
end
class P9 < T::Struct
  const :name, String
  prop :age, Integer, default: 0
end
class C9 < T::Enum
  enums do
    Red = new
    Blue = new("b")
  end
end
s = S9.new
p s.f(1), s.f(2, "x"), s.sum([1, 2, 3])
begin
  s.f("no")
rescue TypeError => e
  puts e.message.lines.first
end
pr = P9.new(name: "a")
p pr.name, pr.age, pr.serialize
p C9::Red.serialize, C9::Blue.serialize, C9.values.size, C9.deserialize("b") == C9::Blue
p T.let(1, Integer), T.cast("x", String)
begin
  T.let("x", Integer)
rescue TypeError => e
  puts e.message.lines.first
end
