require "compat7_strterm"

p C7S.pg_style("1.23,")
p C7S.pg_style("x" * 100)
big = "0123456789" * 100
sub = big[3, 20]           # shared substring (copy-on-write) of a long String
p C7S.cstr(sub)
p C7S.term_at_len(sub)
p C7S.cstr(big[990..])
lit = "frozen literal".freeze
p C7S.cstr(lit), C7S.term_at_len(lit)
s = +"abcdef"
s.slice!(3..)
p C7S.term_at_len(s)
s << "XYZ"
s.chop!
p C7S.term_at_len(s), s
p C7S.resize(+"hello world", 5)
p C7S.resize(+"hi", 300)
r = +"abcdefgh"
p C7S.set_len(r, 3), r
p C7S.fill_capa
p C7S.expand_keeps
p C7S.escape("it's a 'test'")
begin
  C7S.cstr("a\0b")
rescue ArgumentError => e
  p e.message
end
d = big.dup
p C7S.term_at_len(d), C7S.cstr(d).first
GC.start
p C7S.term_at_len(sub), sub

ts = 4.times.map do |i|
  Thread.new do
    ok = true
    200.times do |k|
      x = ("t#{i}-" * (k % 40 + 1))
      y = x[1, k % 30 + 1]
      ok &&= C7S.cstr(y)[1] == y
      ok &&= C7S.pg_style(y)[0] == y + "abcd"
      Thread.pass if k % 17 == 0
    end
    ok
  end
end
p ts.map(&:value)
puts "done"
