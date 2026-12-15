h = {}
i = 0
while i < 2_000_000
  h[i] = i * 2
  i += 1
end
s = 0
i = 0
while i < 4_000_000
  s += h[i >> 1]
  i += 1
end
sh = {}
300_000.times { |k| sh["key#{k % 5000}"] = k }
syms = {a: 1, b: 2, c: 3, d: 4}
3_000_000.times { s += syms[:a] + syms[:d] }
p s, h.size, sh.size
