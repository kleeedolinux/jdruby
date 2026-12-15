def find_first(arr)
  arr.each { |e| return e if e > 2 }
  :none
end
p find_first([1, 2, 3, 4]), find_first([1])
def brk
  r = [1, 2, 3].each { |e| break e * 10 if e == 2 }
  [:after, r]
end
p brk
def nxt = [1, 2, 3].map { |e| next 0 if e == 2; e }
p nxt
def lam_ret
  l = -> { return 5 }
  v = l.call
  [:continued, v]
end
p lam_ret
def proc_ret
  pr = proc { return 7 }
  pr.call
  :unreachable
end
p proc_ret
def ensure_order
  out = []
  [1, 2].each do |e|
    begin
      out << e
      next if e == 1
      return out << :ret
    ensure
      out << :ens
    end
  end
ensure
  out << :outer
end
p ensure_order
def deep
  [1].each { [2].each { [3].each { |e| return e } } }
end
p deep
r = [1, 2, 3].each_with_index do |e, i|
  break [e, i] if i == 1
end
p r
p (catch(:done) { 10.times { |i| throw :done, i if i == 3 }; :never })
orphan = proc { return 1 }
def call_it(pr) = pr.call
begin
  call_it(proc { break 3 })
rescue LocalJumpError => e
  puts "LocalJumpError: #{e.message}"
end
i = 0
res = while i < 5
  i += 1
  break i * 100 if i == 3
end
p res
