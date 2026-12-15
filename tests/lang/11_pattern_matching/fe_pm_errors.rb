def try
  yield
rescue NoMatchingPatternKeyError => e
  p [e.class, e.message, e.key, e.matchee]
rescue NoMatchingPatternError, TypeError => e
  p [e.class, e.message]
end

try { {a: 1} => {b:} }
try { {a: 1, c: {d: 2}} => {c: {e:}} }
try { 99 => String }
try { [1, 2] => [a] }
try { [1, 2] => [a, b, c, *] }
try { 5 => Integer => x if false } rescue p $!
try { case 5; in String; end }
try { case 5; in String; in Symbol; end }
try { case [1]; in [x] if x > 3; end }
try { {a: 1} => {a: String} }
try { {a: 1, b: 2} => {a: 1, **nil} }
try { {a: 1} => {} }
try { 1 => [] }
try { 1 => {x:} }
try { [1, 2, 3] => [*, 9, *] }

class Bad
  def deconstruct = 1
  def deconstruct_keys(k) = 2
end
try { Bad.new => [x] }
try { Bad.new => {x:} }

class Counter
  attr_reader :n
  def initialize = @n = 0
  def deconstruct
    @n += 1
    [1, 2]
  end
end
c = Counter.new
case c
in [3, _] then 1
in [1, 3] then 2
in [_, _] then p :matched
end
p c.n
p(({} in {}), ({a: 1} in {}), ([] in []))
case []
in [] then p :empty
end
x = [1, [2, 3]]
case x
in [Integer => a, [b, *c]] then p [a, b, c]
end
