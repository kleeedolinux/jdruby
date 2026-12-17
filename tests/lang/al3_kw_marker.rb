# al3: the flat keyword form (args [.., v.., MARK]) must never be visible to Ruby code.
def show(*a, **k, &b) = [a, k]
def rest(*a) = a
def opt(a, b = 2, *r, k: 0) = [a, b, r, k]

p show(1, x: 2)
p rest(1, x: 2)
p rest(x: 2)

# method_missing / respond_to_missing? forwarding
class MM
  def method_missing(m, *a, **k, &b) = [m, a, k]
  def respond_to_missing?(*) = true
end
p MM.new.foo(1, z: 3)
p MM.new.foo(z: 3)
class MM2
  def method_missing(m, *a) = [m, a]
  def respond_to_missing?(*) = true
end
p MM2.new.bar(1, z: 3)
p MM2.new.bar(z: 3)
p MM2.new.method(:bar).call(z: 4)

# ruby2_keywords
class R2
  ruby2_keywords def fwd(*a) = a
  ruby2_keywords def fwd2(*a) = show(*a)
end
x = R2.new.fwd(1, q: 1)
p x, Hash.ruby2_keywords_hash?(x.last)
p R2.new.fwd2(1, q: 1)

# Proc#curry, Method#to_proc, lambda arity
l = ->(a, b, k: 0) { [a, b, k] }
p l.curry[1][2]
p l.curry.(1).(2, k: 5) rescue p $!.class
pr = proc { |*a, **k| [a, k] }
p pr.call(1, k: 2)
p pr.curry(2)[1][k: 3]
m = method(:opt).to_proc
p m.call(1, k: 9)
p m.(1, 3, 4, k: 9)
p method(:rest).to_proc.call(k: 1)
p [[1, {k: 2}]].map(&method(:rest))

# send / public_send / __send__ / instance_exec / define_method
p send(:rest, 1, k: 2), __send__(:show, k: 2), send(:opt, 1, k: 3)
p((public_send(:opt, 1, k: 3) rescue $!.class))
p send(:rest, k: 2)
o = Object.new
o.define_singleton_method(:d) { |*a, **k| [a, k] }
p o.d(1, k: 2), o.d(k: 2)
o.define_singleton_method(:e) { |*a| a }
p o.e(k: 2), o.e(1, k: 2)
p o.instance_exec(1, k: 2) { |*a| a }
p o.instance_exec(1, k: 2) { |*a, **k| [a, k] }

# yield / block args seen by builtins
def y1 = yield(1, k: 2)
p y1 { |*a| a }
p y1 { |a, b| [a, b] }
p y1 { |a, **k| [a, k] }
p [1].each_with_object([]).map { |*a| a } rescue p $!
def yy = yield(k: 1)
p yy { |a| a }
p yy { |*a| a }
p yy { _1 }
p yy { it }

# Class#new / initialize with *rest
class C1
  def initialize(*a) = (@a = a)
  attr_reader :a
end
p C1.new(1, k: 2).a, C1.new(k: 2).a
Str = Struct.new(:a, :b)
p Str.new(1, b: 2) rescue p $!.class
KS = Struct.new(:a, :b, keyword_init: true)
p KS.new(a: 1, b: 2)
D = Data.define(:a, :b)
p D.new(a: 1, b: 2), D.new(1, 2)

# super with keywords into rest-only methods
class P1; def m(*a) = a; end
class P2 < P1; def m(*a, **k) = super; end
class P3 < P1; def m(x, k: 1) = super; end
p P2.new.m(1, k: 2), P3.new.m(1, k: 2)

# arrays built from args must not carry the marker
def coll(*a, **k) = [a.size, a, k.size]
p coll(1, 2, a: 1, b: 2)
def kwonly(**k) = k
h = kwonly(a: 1)
h[:z] = 1
p h, kwonly(**h)
p [1, 2].then { |x| rest(*x, k: 1) }
p rest(*[], **{})
p rest(**{})
e = {}
p rest(1, **e)

# Enumerator / to_enum args
def en(*a, **k)
  return to_enum(:en, *a, **k) unless block_given?
  yield 1
end
p en(1, k: 2).size
p to_enum(:rest, 1, k: 2).next rescue p $!.class
p Array.instance_method(:push).bind_call([], 1, k: 2)
p [].push(k: 1), [].push(1, k: 1)
p({}.merge(a: 1))
p Hash.new.update(k: 1)
p format("%{a}", a: 1)
p "x".then { _1 }.then { |s, **k| [s, k] }
