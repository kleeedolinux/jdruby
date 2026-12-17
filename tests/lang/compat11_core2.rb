# compat11: Array assoc/rassoc to_ary, delete on frozen, fetch warning, pop/shift arity,
# Range#eql?/inspect/last, Hash#to_h block TypeError, Proc.allocate, Regexp.last_match args
$stderr = $stdout
el = Object.new
def el.to_ary = [2, 3]
p [[1, 2], el].assoc(2), [[1, 2], el].rassoc(3)
f = [1, 2, 3].freeze
p f.delete(9)
begin
  f.delete(1)
rescue FrozenError => e
  p e.class
end
p [1].fetch(5, 0) { 7 }
begin
  [1, 2].pop(1, 2)
rescue ArgumentError => e
  p e.message
end
begin
  [1, 2].shift(1, 2)
rescue ArgumentError => e
  p e.message
end
p (0..1).eql?(0..1.0), (0..1).eql?(0..1), (0..1) == (0..1.0)
p (nil..nil), (nil...nil), (nil..nil).to_s, (1..), (..1)
begin
  (0..3).last(-1)
rescue ArgumentError => e
  p e.message
end
begin
  {a: 1}.to_h { "x" }
rescue TypeError => e
  p e.message
end
begin
  Proc.allocate
rescue TypeError => e
  p e.message
end
"ab" =~ /(?<x>a)/
p Regexp.last_match(:x), Regexp.last_match(1), Regexp.last_match("x")
begin
  Regexp.last_match(:nope)
rescue IndexError => e
  p e.message
end
begin
  Regexp.last_match(Object.new)
rescue TypeError => e
  p e.class
end
"zz" =~ /q/
p Regexp.last_match(1)
