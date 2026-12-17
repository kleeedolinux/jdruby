# ax1: where the time of bench/micro/array_fixnum_sum.rb and array_float_dot.rb goes.
def t
  t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  yield
  ((Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0) * 1000).round(1)
end

def idx_sum(a)
  s = 0
  i = 0
  n = a.size
  while i < n
    s += a[i]
    i += 1
  end
  s
end

def idx_sum_size(a)
  s = 0
  i = 0
  while i < a.size
    s += a[i]
    i += 1
  end
  s
end

def each_sum(a)
  s = 0
  a.each { |x| s += x }
  s
end

def inject_sum(a)
  a.inject(0) { |m, x| m + x }
end

def dot(x, y, n)
  d = 0.0
  i = 0
  while i < n
    d += x[i] * y[i]
    i += 1
  end
  d
end

N = 1_000_000
r = {}
r[:new_fix] = t { $a = Array.new(N) { |i| i & 1023 } }
a = $a
x = y = nil
r[:new_flo] = t { x = Array.new(N) { |i| i * 0.5 }; y = Array.new(N) { |i| 1.0 / (i + 1) } }
chk = 0
3.times { chk += idx_sum(a) + idx_sum_size(a) + each_sum(a) + inject_sum(a) + dot(x, y, N).to_i }
r[:idx] = t { 10.times { chk += idx_sum(a) } }
r[:idx_size] = t { 10.times { chk += idx_sum_size(a) } }
r[:each] = t { 10.times { chk += each_sum(a) } }
r[:inject] = t { 10.times { chk += inject_sum(a) } }
r[:sum] = t { 10.times { chk += a.sum } }
r[:dot] = t { 5.times { chk += dot(x, y, N).to_i } }
# top-level loop like the benchmark (locals captured by blocks live in an Env)
s = 0
r[:top_idx] = t do
  10.times do
    i = 0
    while i < a.size
      s += a[i]
      i += 1
    end
  end
end
p chk + s
puts r.map { |k, v| "#{k}=#{v}ms" }.join(" ")
