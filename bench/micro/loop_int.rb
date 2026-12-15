i = 0
s = 0
while i < 60_000_000
  s += i & 7
  s ^= i
  i += 1
end
p s
