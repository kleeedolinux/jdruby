# Ractor message copying follows Ruby's clone protocol and keeps graph identity.
Warning[:experimental] = false
class Packet
  attr_reader :item, :copied
  def initialize(item)
    @item = item
  end
  def clone(*) = raise("called user #clone")
  def initialize_clone(other)
    super
    @copied = true
  end
end
port = Ractor::Port.new
shared = +"sample"
message = Packet.new(shared)
port << message
duplicate = port.receive
p [duplicate.item, duplicate.item.equal?(shared), duplicate.copied, message.copied]
port.send(message, move: true)
moved = port.receive
p [moved.item, moved.copied]
begin
  shared.length
rescue Ractor::MovedError => e
  p e.class
end

Point = Struct.new(:value)
Entry = Data.define(:value)
key = +"a"
range = key..+"z"
data = Entry.new(value: key)
table = {}.compare_by_identity
table[key] = key
port << [range, Point.new(key), data, table]
copy_range, point, copy_data, copy_table = port.receive
p [copy_range.begin.equal?(key), copy_range.begin.equal?(point.value), copy_data.value.equal?(point.value)]
p [copy_range.frozen?, copy_data.frozen?, copy_table.compare_by_identity?, copy_table.keys.first.equal?(point.value)]

# Cycles and aliases across fields, arrays and hashes.
original = Point.new(nil)
original.value = Hash.new(original)
original.value[:again] = [original]
port << original
copy = port.receive
p [copy.equal?(original), copy.value.default.equal?(copy), copy.value[:again].first.equal?(copy)]

# Copying a hash must not dispatch to user-defined #hash while its keys
# are only partly initialized.
class CountedKey
  attr_reader :calls
  def initialize
    @calls = 0
  end
  def hash
    @calls += 1
    42
  end
end
key = CountedKey.new
table = {key => :value}
port << table
copy = port.receive
p [key.calls, copy.keys.first.calls]
port.send(table, move: true)
p port.receive.keys.first.calls

# Larger identity hashes use a bucket index, with one key per object.
index = {}.compare_by_identity
25.times { |n| index[Object.new] = n }
port << index
copy = port.receive
p [copy.size, copy.values, copy.keys.none? { |key| index.key?(key) }]
