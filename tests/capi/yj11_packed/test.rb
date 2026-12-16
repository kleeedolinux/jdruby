require "yj11_packed"

a = [1, 2, 3, 4]
p YJ11P.sum_ptr(a)
p YJ11P.fill_strings(a)
GC.start
p a, a.sum("")
f = [1.5, 2.5, 3.5]
p YJ11P.entry_store(f)
GC.start
p f
b = Array.new(5) { |i| i * 2 }
p YJ11P.sum_ptr(b), YJ11P.fill_strings(b).map(&:upcase)
