part = ARGV[0].to_i
s = 0
if part == 1
  h = {}
  i = 0
  while i < 2_000_000
    h[i] = i * 2
    i += 1
  end
  p h.size
elsif part == 2
  sh = {}
  300_000.times { |k| sh["key#{k % 5000}"] = k }
  p sh.size
else
  syms = {a: 1, b: 2, c: 3, d: 4}
  3_000_000.times { s += syms[:a] + syms[:d] }
  p s
end
