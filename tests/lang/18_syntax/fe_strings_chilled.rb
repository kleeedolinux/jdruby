p __ENCODING__
s = "lit"
p s.frozen?
s << "x"
p s
t = "a#{1}b"
p t.frozen?
p :sym.to_s.frozen?
p 'single'.frozen?
p %w[a b][0].frozen?
p "x".dup.frozen?
p String.new("x").frozen?
u = "abc"
u.upcase!
p u
h = <<~EOS
  heredoc
EOS
p h.frozen?
h << "!"
p h
def lit = "same"
p lit.equal?(lit)
p "abc".encoding
p "\xff".b.encoding
p ?a, ?a.frozen?
