# comment at top
x = 1 # trailing comment
=begin
x = 2
=end
p x
y = [
  1, # one
  2  # two
]
p y
z = {
  a: 1,
  b: 2,
}
p z
def m(
  a,
  b = 2
)
  a + b
end
p m(1)
p m(
  3,
  4,
)
v = 1 +
  2 +
  3
p v
w = [1, 2, 3]
  .map { _1 * 2 }
  .select { _1 > 2 }
p w
long = true &&
  false
p long
q = (
  10
)
p q
r = if true then 1
    else 2 end
p r
p(1,
  2)
s = <<~EOS # heredoc with trailing comment
  body
EOS
p s
p __LINE__
;;; p :semis
p [1, 2,
   3]
t = 5;
p t
# encoding comment not first line: no effect
p "x".encoding
p 1.
  succ
p [1, 2].
  map { _1 }
