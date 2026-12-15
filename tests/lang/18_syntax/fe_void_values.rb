# values of statements whose result is (or is not) used
def last_masgn = (a, b = 1, 2)
p last_masgn
def masgn_in_if(c)
  if c
    x, y = 3, 4
  else
    x, y = 5, 6
  end
end
p masgn_in_if(true), masgn_in_if(false)
def masgn_unless = (x, y = 7, 8 unless false)
p masgn_unless
r = [1, 2].map { |v| a, b = v, v * 2 }
p r
def nested_paren = ((a, b = 9, 10))
p nested_paren
def while_val
  i = 0
  while i < 2
    a, b = i, i
    i += 1
  end
end
p while_val
v = begin
  q, w = :q, :w
end
p v
def case_val(x)
  case x
  when 1 then a, b = :one, 1
  else a, b = :other, 0
  end
end
p case_val(1), case_val(2)
z = (m, n = 1, 2; [n, m])
p z
def ternary(c) = c ? (a, b = 1, 2) : (a, b = 3, 4)
p ternary(true), ternary(false)
y = [(e, f = 5, 6), :after]
p y
def ens_val
  a, b = 1, 2
ensure
  c, d = 3, 4
end
p ens_val
def resc_val
  raise "x"
rescue
  a, b = :r, :s
end
p resc_val
l = -> { a, b = :la, :lb }
p l.call
p(proc { x, y = 1, 2 }.call)
cnt = 0
3.times { cnt, _ = cnt + 1, nil }
p cnt
