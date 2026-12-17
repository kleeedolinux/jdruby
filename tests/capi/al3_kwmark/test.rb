require "al3_kwmark"

p AL3K.raw(1, k: 2)
p AL3K.raw(k: 2)
p AL3K.raw(1, {k: 2})
h = {a: 1}
p AL3K.raw(**h)
p AL3K.raw(1, **h, b: 2)
p AL3K.raw(1, **{})
p AL3K.scan(1, 2, k: 3)
p AL3K.scan(1, k: 3)
p AL3K.scan(1, 2)
p AL3K.kwargs(x: 1)
p AL3K.kwargs(x: 1, y: 2)
p((AL3K.kwargs(y: 2) rescue $!.message))
p((AL3K.kwargs(x: 1, z: 2) rescue $!.message))
p AL3K.send(:raw, 1, k: 2)
p AL3K.method(:raw).call(1, k: 2)
p AL3K.method(:raw).to_proc.(k: 2)
def yk = yield(1, k: 2)
p yk(&AL3K.method(:raw))
class AL3F
  def m(*a, **k) = [a, k]
end
p AL3F.new.fwd(1, k: 2)
p AL3F.new.fwd(1, {k: 2})
p AL3F.new.fwd(k: 2)
p AL3F.new.public_send(:fwd, 1, k: 2)
pr = proc { |*a, **k| AL3K.raw(*a, **k) }
p pr.call(1, k: 2), pr.(1)
p [[1, 2]].map { |a, b| AL3K.raw(a, b: b) }
