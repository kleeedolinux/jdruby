# ObjectSpace.memsize_of by kind (CRuby 4.0 reference values)
require "objspace"
class O0; end
class O2; def initialize; @a = 1; @b = 2; end; end
class O4; def initialize; @a = 1; @b = 2; @c = 3; @d = 4; end; end
class O8; def initialize; @a = 1; @b = 2; @c = 3; @d = 4; @e = 5; @f = 6; @g = 7; @h = 8; end; end
S3 = Struct.new(:a, :b, :c)
objs = {
  o0: O0.new, o2: O2.new, o4: O4.new, o8: O8.new,
  s0: +"", s23: "x" * 23, s24: "x" * 24, s100: "y" * 100, s1000: "z" * 1000,
  a0: [], a3: [1, 2, 3],
  h0: {}, h1: {a: 1}, h8: (1..8).to_h { [_1, _1] }, h9: (1..9).to_h { [_1, _1] },
  st: S3.new(1, 2, 3), pr: proc {}, fl: 1.5, big: 2**100, sym: :abc, nil: nil, int: 1,
  rng: (1..2), rx: /ab/, tm: Time.at(0)
}
objs.each { |k, v| puts "#{k} #{ObjectSpace.memsize_of(v)}" }
