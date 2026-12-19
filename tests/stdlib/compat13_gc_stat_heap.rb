# Querying a pool or every pool should preserve caller-owned hashes,
# subclasses, unrelated fields and insertion order.
class C13HeapHash < Hash
  def [](_)
    raise "called []"
  end

  def []=(_, _)
    raise "called []="
  end
end

heaps = GC.stat_heap
p [heaps.keys, heaps.values.first.keys]
p heaps.map { |i, h| [i, h[:slot_size], h.values.all? { |v| v.is_a?(Integer) && v >= 0 }] }
p heaps.all? { |i, h| h.keys.all? { |key| GC.stat_heap(i, key).is_a?(Integer) } }
p [GC.stat_heap(nil).keys, GC.stat_heap(4, nil)[:slot_size]]
p GC.stat_heap(2, custom: true).keys

out = { other: :ok, slot_size: :old }
p [GC.stat_heap(2, out).equal?(out), out.keys, out[:slot_size], out[:other]]
child = C13HeapHash.new
all = { other: :ok, 1 => nil, 2 => child }
result = GC.stat_heap(nil, all)
p [result.equal?(all), result.keys, result[1].class, result[2].equal?(child), child.fetch(:slot_size)]
p GC.stat_heap(nil, C13HeapHash.new).keys
p GC.stat_heap(nil, heaps.freeze).equal?(heaps)

def c13_heap_allocation_delta(heaps)
  before = GC.stat(:total_allocated_objects)
  GC.stat_heap(2, :slot_size)
  GC.stat_heap(2, heaps[2])
  GC.stat_heap(nil, heaps)
  GC.stat(:total_allocated_objects) - before
end
c13_heap_allocation_delta(heaps)
p c13_heap_allocation_delta(heaps)

seen = []
with_default = Hash.new do |h, i|
  # Default procs may inspect the same pool or trigger a collection.
  GC.start if i == 1
  seen << GC.stat_heap(i, :slot_size)
  h[i] = { extra: true }
end
p [GC.stat_heap(nil, with_default).keys, seen, with_default.fetch(1).keys]
missing = Hash.new { |_, i| { index: i } }
p GC.stat_heap(nil, missing).keys

def c13_pool_error(*args)
  GC.stat_heap(*args)
  p :accepted
rescue StandardError => e
  p [e.class, e.message]
end

obj = Object.new
def obj.to_int
  raise "converted heap index"
end
[
  [obj], [0.0], ["0"], [false], [:slot_size], [{}], [nil, :slot_size], [nil, 2],
  [3, "slot_size"], [0, :missing], [0, false], [0, 1, 2], [0, :"bad key"],
  [-1], [5], [5, []], [5, :missing], [2**31 - 1], [2**31], [-2**31 - 1], [2**40],
  [2**62], [-2**62], [2**96], [2, {}.freeze], [nil, {0 => {}.freeze}], [nil, {}.freeze]
].each { |args| c13_pool_error(*args) }
