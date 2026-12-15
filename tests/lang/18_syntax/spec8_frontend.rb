# spec8: front-end semantics checked against CRuby 4.0
BEGIN { puts "BEGIN runs first" }
puts "main start"

# masgn evaluation order
$log = []
def t(x); $log << x; x; end
o = Object.new
def o.[]=(k, v); $log << [:aset, k, v]; end
def o.a=(v); $log << [:attr, v]; end
o[t(1)], o.a = t(:x), t(:y)
p $log
$log = []
a, (b, *c), d = t(1), [t(2), t(3), t(4)], t(5)
p [a, b, c, d, $log]
x = [1, 2]
r = (m, n = x)
p [m, n, r.equal?(x)]

# NoMatchingPatternKeyError
begin
  case {a: 1}
  in {b:} then 1
  end
rescue NoMatchingPatternKeyError => e
  p [e.class, e.key, e.matchee, e.message]
end
begin
  {a: 1} => {a: String}
rescue NoMatchingPatternError => e
  p [e.class, e.message]
end

# deconstruct caching / type check
class D
  def initialize; @n = 0; end
  def deconstruct; @n += 1; $log << @n; [1, 2]; end
end
$log = []
d = D.new
case d
in [0, _] then p :no
in [1, 3] then p :no
in [1, 2] then p :yes
end
p $log
class BadD; def deconstruct; :nope; end; end
begin
  case BadD.new
  in [1] then 1
  end
rescue TypeError => e
  p [e.class, e.message]
end
class BadK; def deconstruct_keys(k); [1]; end; end
begin
  case BadK.new
  in {a:} then 1
  end
rescue TypeError => e
  p [e.class, e.message]
end

# flip-flop state in blocks
res = []
3.times do
  (1..6).each { |i| res << i if (i == 2)..(i == 4) }
end
p res
res = []
pr = proc { |i| (i == 2)...(i == 2) }
p (1..5).map(&pr)

# define_method block return
class DM
  define_method(:m) { |x| return x * 2; :never }
  define_method(:n, &proc { return 7 }) rescue p $!.class
end
p DM.new.m(4)
p DM.new.n rescue p [$!.class]
l = lambda { return 3 }
class DM; end
DM.define_method(:q, &l)
p DM.new.q

# END runs once
2.times { END { puts "END once" } }
at_exit { puts "at_exit" }

# __ENCODING__
p __ENCODING__

# eval-created locals across evals
b = binding
eval("ev1 = 10", b)
p eval("ev1", b)
p b.local_variable_defined?(:ev1)
eval("ev2 = 5")
p (eval("ev2") rescue $!.class)
p defined?(ev1)

# defined? for private methods
p defined?(puts)
p defined?(self.puts)
p defined?(Object.new.puts)
p defined?(String.new.upcase)
p defined?(zzz_nope)
class PrivD; private def pv; end; def chk; [defined?(pv), defined?(self.pv)]; end; end
p PrivD.new.chk
puts "main end"
