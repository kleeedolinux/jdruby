size = 900
sum = 0
y = 0
while y < size
  ci = 2.0 * y / size - 1.0
  x = 0
  while x < size
    cr = 2.0 * x / size - 1.5
    zr = 0.0
    zi = 0.0
    i = 0
    while i < 50
      tr = zr * zr - zi * zi + cr
      zi = 2.0 * zr * zi + ci
      zr = tr
      break if zr * zr + zi * zi > 4.0
      i += 1
    end
    sum += i
    x += 1
  end
  y += 1
end
p sum
