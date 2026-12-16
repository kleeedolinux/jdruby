# rt22: large buffers that grow (Array, String, Hash) under a small
# address-space limit (run with `ulimit -v`): must not fail.
a = []
3_000_000.times { |i| a << i }
s = +""
200_000.times { s << "abcdefghij" }
h = {}
300_000.times { |i| h[i] = i }
puts [a.size, s.size, h.size].inspect
