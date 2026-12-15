i = 0
x = 0.0
while i < 30_000_000
  x += i * 0.5 - x * 0.25
  i += 1
end
p x.round(3)
