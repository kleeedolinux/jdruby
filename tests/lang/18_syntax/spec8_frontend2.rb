# spec8: more front-end corners checked against CRuby 4.0

# implicit block params and binding
p [1].map { it * 2 }
p [3].map { _1 + 1 }
p [[1, 2]].map { _1 + _2 }
p [5].map { binding.local_variables }
p [5].map { it; binding.local_variables }
p [5].map { _1; binding.local_variable_defined?(:_1) }

# bare super with repeated underscore params
class SA; def m(a, b, c = 3) = [a, b, c]; end
class SB < SA; def m(_, _, c = 9) = super; end
p SB.new.m(1, 2)

# anonymous argument forwarding
def fw(*, **, &) = tgt(*, **, &)
def tgt(*a, **k, &b) = [a, k, b&.call]
p fw(1, 2, x: 3) { :blk }
def fw2(...) = tgt(...)
p fw2(4, y: 5)

# multiple assignment with splat and nested
a, (b, (c, d)), *e = 1, [2, [3, 4]], 5, 6
p [a, b, c, d, e]
h = {}
h[:x], h[:y] = 1, 2
p h

# rescue modifiers / ensure order
def ens
  yield
ensure
  puts "ensure"
end
p(ens { 42 })
x = (raise "boom" rescue "saved")
p x

# safe navigation with assignment
o = nil
o&.foo = 1
p o
s = Struct.new(:v).new(1)
s&.v += 1
p s.v

# pattern matching: find pattern, pin, alternative
case [1, 42, "x", :y]
in [*, String => str, *post]
  p [str, post]
end
v = 42
case 42
in ^v then p :pinned
end
case {k: [1, 2]}
in {k: [Integer => a1, *]} | {k: nil}
  p a1
end
p(1 in Integer | Float)

# endless methods and one-line pattern
def sq(x) = x * x
p sq(7)
cfg = {db: {user: "u"}}
cfg => {db: {user:}}
p user

# numbered block param in nested lambda
p [[1, 2], [3, 4]].map { |pair| pair.sum { _1 * 10 } }

# string escapes and heredocs
t = <<~EOS
  a
    b\tc
EOS
p t
p "\u{1F600}".bytesize, ?a, "a" "b"

# __method__ in blocks and define_method
class MM; define_method(:dm) { __method__ }; def nm = [1].map { __method__ }.first; end
p MM.new.dm, MM.new.nm
