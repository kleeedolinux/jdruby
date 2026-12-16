# yj8: Hash#each/each_pair/map block argument shapes (== CRuby) with the pair-yield fast path.
h = { a: 1, b: [2, 3] }
out = []
h.each { |k, v| out << [k, v] }
h.each { |k| out << k }
h.each { |*a| out << a }
h.each { |k, v, w| out << [k, v, w] }
h.each { |k, (x, y)| out << [k, x, y] }
h.each { |k, v = 9| out << [k, v] }
h.each { |k, *r| out << [k, r] }
h.each { |k, v, kw: 1| out << [k, v, kw] }
h.each { |k, v, &blk| out << [k, v, blk] }
h.each_pair { |k, v| out << [:pair, k, v] }
begin; h.each(&->(k) { out << [:lam1, k] }); rescue ArgumentError => e; out << e.message; end
h.each(&proc { |k, v| out << [:proc, k, v] })
def mm(k, v) = [k, v]
out << h.map(&method(:mm))
out << h.map { |k, v| "#{k}=#{v}" }
out << h.map { |pair| pair }
out << h.map(&:first)
out << h.map { _1 }
out << h.map { [_1, _2] }
out << h.map { it }
e = h.each
out << e.next
r = h.each { |k, v| break [k, v] if k == :b }
out << r
p out
p :ok
