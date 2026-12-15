def collatz(n)
  steps = 0
  until n == 1
    n = n.even? ? n / 2 : 3 * n + 1
    steps += 1
  end
  steps
end
p collatz(27)
def primes(limit)
  sieve = Array.new(limit + 1, true)
  sieve[0] = sieve[1] = false
  i = 2
  while i * i <= limit
    if sieve[i]
      j = i * i
      while j <= limit
        sieve[j] = false
        j += i
      end
    end
    i += 1
  end
  sieve.each_index.select { sieve[_1] }
end
p primes(50)
def bubble(a)
  a = a.dup
  loop do
    swapped = false
    (a.size - 1).times do |i|
      if a[i] > a[i + 1]
        a[i], a[i + 1] = a[i + 1], a[i]
        swapped = true
      end
    end
    break unless swapped
  end
  a
end
p bubble([5, 3, 8, 1, 9, 2])
def fib_iter(n)
  a, b = 0, 1
  n.times { a, b = b, a + b }
  a
end
p fib_iter(30), fib_iter(90)
def gcd(a, b)
  a, b = b, a % b while b != 0
  a
end
p gcd(48, 18)
def nested_loops
  res = []
  i = 0
  while i < 3
    j = 0
    while j < 3
      j += 1
      next if j == 2
      res << [i, j]
    end
    i += 1
  end
  res
end
p nested_loops
def perm(a)
  return [a] if a.size <= 1
  a.flat_map { |x| perm(a - [x]).map { [x] + _1 } }
end
p perm([1, 2, 3])
def matrix_mult(a, b)
  a.map { |row| b.transpose.map { |col| row.zip(col).sum { _1 * _2 } } }
end
p matrix_mult([[1, 2], [3, 4]], [[5, 6], [7, 8]])
def hanoi(n, from, to, via, moves = [])
  return moves if n == 0
  hanoi(n - 1, from, via, to, moves)
  moves << [from, to]
  hanoi(n - 1, via, to, from, moves)
end
p hanoi(3, :a, :c, :b).size
x = 0
x += 1 until x * x > 200
p x
str = +""
i = 0
str << (i += 1).to_s while i < 5
p str
def qsort(a) = a.empty? ? [] : (piv, *rest = a; qsort(rest.select { _1 < piv }) + [piv] + qsort(rest.reject { _1 < piv }))
p qsort([3, 6, 1, 8, 2, 9, 4])
