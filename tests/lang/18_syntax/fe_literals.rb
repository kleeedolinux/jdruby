p 1_000, 0x1F, 0o17, 017, 0b101, 1e3, 1.5e-3, 12r, 1.5r, 3i, 2ri
p 2**64, -2**63, 0xffff_ffff_ffff_ffff, 1_2.3_4
p ?a, ?\n, "é", "\u{1F600}".bytesize, "\x41\101", "\e".ord, "\s", "\C-a".ord, "\M-a".bytes
p 'a\'b\\c', 'no #{interp}', "tab\tnl\\n"
p %q(paren (nested) ok), %Q[brk #{1 + 1}], %(plain #{2}), %w[a b #{c}], %W[a#{1} b], %i[x y], %I[s#{1} t]
p :"quoted sym", :"interp#{3}", :+, :[]=, :a?, :b!, :c=, %s(lit)
p [1, *[2, 3], *nil, 4], [*1..3], { a: 1, "b": 2, "c d" => 3, 4 => 5 }
x = 1
p({ x:, y: 2 })
def kw = { x: 1 }
p({ **kw, z: 3 })
p 1..2, 1...2, (1..), (..5), ("a".."c").to_a
p /a(?<n>b)c/ix, %r{a/b}m, /#{x}+/o
p 1.0 / 3, 1e100, 1.0e-5, Float::INFINITY, -0.0, 2.5.round, 3.5.round, 100.0.to_s, 1.23456789012345e+15
p "a" "b" 'c'
p "con" \
  "tinued"
p __LINE__, __FILE__.end_with?(".rb"), __dir__.nil?
p <<A + <<B
first
A
second
B
p <<-X
  indented end
  X
p <<~Y
    squiggly
      keep
  Y
p <<~'Z'
  raw #{x}
Z
p <<~E.lines.size
  one
  #{x}
  three
E
p(<<~Q)
  a\
  b
Q
p "%05.2f|%-4s|%x|%o|%e|%+d" % [3.14159, "ab", 255, 8, 12345.678, 5]
p "abc"[1..], "abc"[-2, 2], "héllo".size, "héllo".bytesize
