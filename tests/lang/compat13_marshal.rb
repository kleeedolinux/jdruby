random = Random.new(42)
1000.times { random.rand }
state, left, seed = random.send(:marshal_dump)
copy = Marshal.load(Marshal.dump(random))
p [state.bit_length, left, seed, copy == random]
p [random.rand(1000), copy.rand(1000), random.bytes(7) == copy.bytes(7)]
begin
  raise "cause"
rescue
  begin
    raise ArgumentError, "message"
  rescue => error
    copy = Marshal.load(Marshal.dump(error))
    p [copy.class, copy.message, copy.cause.class, copy.cause.message]
  end
end
module C13Extended
end
class C13Loaded
  attr_reader :extended
  def marshal_dump = "data"
  def marshal_load(data)
    @extended = [is_a?(C13Extended), data.is_a?(C13Extended)]
  end
end
obj = C13Loaded.new.extend(C13Extended)
p Marshal.load(Marshal.dump(obj)).extended
dump = Marshal.dump(C13Loaded.new)
p Marshal.load(dump[0, 2] + "e:\x10C13Extended" + dump[2..]).extended
s = +"plain"
s.instance_variable_set(:@x, 17)
list = [s, s, :x, :x]
list << list
seen = []
reloaded = Marshal.load(Marshal.dump(list), proc { |v| seen << [v.class, v.frozen?]; v }, freeze: true)
p [seen, reloaded[0].equal?(reloaded[1]), reloaded[0].instance_variable_get(:@x), reloaded.last.equal?(reloaded)]
rx = Regexp.new("a".encode("UTF-32LE"))
copy = Marshal.load(Marshal.dump(rx))
p [copy.encoding.name, copy.source.encoding.name, copy.source.bytes]
%w[UTF-16BE UTF-16LE UTF-32BE UTF-32LE].each do |enc|
  regexp = Regexp.new("a(b+)".encode(enc))
  stored = Marshal.load(Marshal.dump(regexp))
  p [stored.encoding.name, stored.options, stored.source.encode("UTF-8")]
end

C13Link = Struct.new(:value, :child, keyword_init: true) do
  def members = raise("use internal member names")
  def to_a = raise("use internal member values")
  def []=(*args)
    raise "use internal member access"
  end
end
link = C13Link.new(value: 42)
link.child = link
copy = Marshal.load(Marshal.dump(link))
p [copy.value, copy.child.equal?(copy)]
C13Pair = Data.define(:first, :last)
pair = Marshal.load(Marshal.dump(C13Pair.new(1, 2)))
p [pair.first, pair.last, pair.frozen?]

keys = [+"key", +"key"]
table = {}.compare_by_identity
table[keys[0]] = 1
table[keys[1]] = 2
loaded, original = Marshal.load(Marshal.dump([table, keys]))
p [loaded.compare_by_identity?, loaded.size, original.map { |k| loaded[k] }]

identity_set = Set.new.compare_by_identity
keys.each { |k| identity_set.add(k) }
loaded, original = Marshal.load(Marshal.dump([identity_set, keys]))
p [loaded.compare_by_identity?, loaded.size, original.map { |k| loaded.include?(k) }]
looping = Set.new.compare_by_identity
looping.add(looping)
copy = Marshal.load(Marshal.dump(looping))
p [copy.compare_by_identity?, copy.first.equal?(copy)]

module C13Front
  def value = [:front, super]
end
class C13Original
  def value = :base
end
item = C13Original.new
item.singleton_class.prepend(C13Front)
p Marshal.load(Marshal.dump(item)).value
module C13Tail
end
mixed = C13Original.new.extend(C13Tail)
mixed.singleton_class.prepend(C13Front)
begin
  Marshal.load(Marshal.dump(mixed))
rescue => e
  p [e.class, e.message]
end

class C13Depth
  def _dump(limit) = limit.to_s
  def self._load(string) = string.to_i
end
p Marshal.load(Marshal.dump([C13Depth.new]))
p Marshal.load(Marshal.dump([C13Depth.new], 4))

class C13RecursiveDump
  def _dump(_limit)
    payload = +"payload"
    payload.instance_variable_set(:@owner, self)
    payload
  end
end
begin
  Marshal.dump(C13RecursiveDump.new)
rescue RuntimeError => e
  p [e.class, e.message]
end

class C13BadDump
  def _dump(_limit) = nil
end
begin
  Marshal.dump(C13BadDump.new)
rescue TypeError => e
  p [e.class, e.message]
end

wide = "abc".encode("UTF-16BE")
wide2 = "xyz".encode("UTF-16BE")
payload = Marshal.dump([wide, wide2, wide.to_sym, wide, 1 << 35, 1 << 35, wide2])
loaded = Marshal.load(payload)
p [loaded[2].encoding.name, loaded[0].equal?(loaded[3]), loaded[1].equal?(loaded[6])]
p payload.bytes
