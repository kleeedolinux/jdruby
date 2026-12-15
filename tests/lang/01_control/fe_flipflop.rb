def sel(xs)
  xs.select { |x| (x == 2)..(x == 4) }
end
p sel([1, 2, 3, 4, 5, 2, 9, 4, 1])
p sel([1, 2, 3])

def sel3(xs)
  out = []
  xs.each { |x| out << x if (x % 3 == 0)...(x % 3 == 0) }
  out
end
p sel3((1..12).to_a)

r = []
(1..10).each { |i| r << i if (i == 3)..(i == 3) }
p r

def loopy
  out = []
  i = 0
  while i < 10
    i += 1
    out << i if (i == 2)..(i == 5)
  end
  out
end
p loopy
p loopy

lines = %w[a BEGIN b c END d BEGIN e END]
p(lines.select { |l| (l == "BEGIN")..(l == "END") })
pr = proc { |x| (x > 5)..(x > 7) ? :in : :out }
p (1..10).map(&pr)
