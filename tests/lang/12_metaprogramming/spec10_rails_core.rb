# spec10: Rails-facing core semantics (repros from tests/gems/repro)
# 1) Regexp#to_s absorbs a whole-source option group
p Regexp.new(/.*/m.to_s).to_s, /(?i)ab/.to_s, /(?m:a)|(b)/.to_s, Regexp.new("(?i-m:x)").to_s
p Regexp.new(/a(b)c/ix.to_s).to_s
# 2) LoadError#path for a failed load
begin; load "nor/this/one.rb"; rescue LoadError => e; p e.path; end
# 3) Rational#<=> goes through other.coerce
class X10 < Numeric; def coerce(o) = [o, 1.0 / 0]; end
p [Rational(1, 2) <=> X10.new, Rational(1, 2) <=> "x", Rational(1, 2) <=> 1]
# 4) Enumerator#next runs its block in its own Fiber
outer = Fiber.current
e = Enumerator.new { |y| y << Fiber.current.equal?(outer); y << Fiber.current.class }
p e.next, e.next
