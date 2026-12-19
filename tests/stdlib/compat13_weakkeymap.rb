# String keys keep their identity. WeakKeyMap compares the lookup key to the
# stored key only on a hash collision, including on getkey and delete.
map = ObjectSpace::WeakKeyMap.new
key = +"original"
map[key] = :original
p map.key?(key.dup), map.getkey(key.dup).equal?(key), key.frozen?
replacement = key.dup
p map.send(:[]=, replacement, nil), map.key?(key), map.getkey(key).equal?(replacement)
p map.dup.key?(key), map.clone.key?(key)
p map.delete(key.dup) { :miss }, map.delete(key) { |k| k.equal?(key) }
p map.inspect.match?(/\A#<ObjectSpace::WeakKeyMap:0x\h+ size=0>\z/)
begin
  map[BasicObject.new] = 1
rescue NoMethodError => e
  p e.class
end
begin
  map[1 << 200] = true
rescue ArgumentError => e
  p e.class, e.message
end

class WeakLookupKey
  attr_reader :id, :compared
  def initialize(id, code)
    @id = id
    @code = code
    @compared = []
  end
  def eql?(other)
    @compared << other.id
    GC.start
    other.id == id
  end
  private
  def hash = @code
end

stored = WeakLookupKey.new(:a, 7)
equal_key = WeakLookupKey.new(:a, 7)
other = WeakLookupKey.new(:b, 7)
miss = WeakLookupKey.new(:a, 8)
map[stored] = :kept
p map.getkey(stored).equal?(stored), map[miss], miss.compared
p map[other], other.compared, map.getkey(equal_key).equal?(stored)
p map.delete(equal_key), equal_key.compared, stored.compared
p map.clear.equal?(map)

# Exercise both insertion and overwriting on an old map. Values with no
# outside reference stay reachable, while unreferenced keys can die.
keys = Array.new(128) { |i| [i] }
keys.each { |k| map[k] = false }
GC.start
keys.each { |k| map[k] = [k.first.to_s] }
3.times { GC.start }
p keys.all? { |k| map[k.dup] == [k.first.to_s] && map.getkey(k).equal?(k) }
def temporary_keys(map)
  512.times { |i| map[i.to_s] = i }
end
temporary_keys(map)
3.times { GC.start }
p 512.times.any? { |i| !map.key?(i.to_s) }, map.key?(keys.last)

# The identity map shares weak-owner tracking but never keeps values alive.
weak = ObjectSpace::WeakMap.new
p weak.send(:[]=, key, replacement), weak.dup.size, weak.clone.size
keys.each { |k| weak[k] = k }
GC.start
p weak.keys.size == keys.size + 1, weak.values.size == keys.size + 1, weak[key].equal?(replacement)
weak.each do |k, v|
  GC.start if k.equal?(key)
  raise unless weak[k].equal?(v)
end
p keys.all? { |k| weak[k].equal?(k) }
