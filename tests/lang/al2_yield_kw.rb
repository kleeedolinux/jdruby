def y1 = yield(1, k: 2)
def y2 = yield(k: 2, j: 3)
def y3(h) = yield(**h)
def y4 = yield(1, k: 2, z: 9)
p(y1 { |a, k:| [a, k] })
p(y1 { |a, h| [a, h] })
p(y1 { |*a| a })
p(y1 { |a, **o| [a, o] })
p(y2 { |h| h })
p(y2 { |k:, j: 0| [k, j] })
p(y3({}) { |*a| a })
p(y3({ k: 1 }) { |*a| a })
p(y3({ k: 1 }) { |k: 0| k })
p(y1(&:itself).inspect) rescue p $!.class
p(y2(&lambda { |k:, j:| k + j }))
p(y2(&proc { |**o| o }))
p(y1(&method(:p).to_proc))
begin
  y4 { |a, k:| a }
rescue ArgumentError => e
  p e.message
end
begin
  y2(&lambda { |x| x })
  p :ok
rescue ArgumentError => e
  p e.message
end
def r2(*a) = a
p(y1 { |*a, **kw| [a, kw] })
p([[1, 2]].each { |a, k: 0| p [a, k] })
x = y1 { |a, k:| binding.local_variables }
p x
def r(a) = yield(*a)
p(r(nil) { |*a| a }, r([]) { |*a| a }, r(1) { |*a| a }, r([1, 2]) { |a, b| [a, b] })
def k(a) = yield(*a, b: true)
p(k(nil) { |*a, **o| [a, o] }, k([1]) { |*a| a })
