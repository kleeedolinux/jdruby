# frozen_string_literal: false
require "objspace"
require "json"

# Reachable objects are distinct by identity. Do not call user methods on
# the references, including when a queue uses a private backing array.
left = +"same"
right = left.dup
refs = ObjectSpace.reachable_objects_from([left, right, left, 1, nil])
p refs.size, refs.include?(Array), [left, right].all? { |s| refs.one? { |r| r.equal?(s) } }
p [nil, false, 1, :key].map { |v| ObjectSpace.reachable_objects_from(v) }
obj = Object.new
obj.instance_variable_set(:@ref, left)
p ObjectSpace.reachable_objects_from(obj).include?(left)
q = SizedQueue.new(1)
q << obj
refs = ObjectSpace.reachable_objects_from(q)
p (refs + refs.flat_map { |r| ObjectSpace.reachable_objects_from(r) }).include?(obj)

# The source site belongs to the allocation, survives later collections and
# is preserved when a nested trace ends or a TracePoint changes state.
literal = text = nil
line = ObjectSpace.trace_object_allocations do
  literal = [1, 2, 3]
  source_line = __LINE__ - 1
  ObjectSpace.trace_object_allocations { TracePoint.new(:line) {}.enable {} }
  text = ["compat", "objectspace"].join("-")
  source_line
end
GC.start
generation = ObjectSpace.allocation_generation(text)
p ObjectSpace.allocation_sourcefile(literal) == __FILE__
p ObjectSpace.allocation_sourceline(literal) == line
p generation.is_a?(Integer), ObjectSpace.allocation_sourcefile(text) == __FILE__
dump = JSON.parse(ObjectSpace.dump(text))
p dump.values_at("type", "value", "bytesize"), dump["generation"] == generation
heap = ObjectSpace.dump_all(output: :string, since: generation, shapes: false)
p heap.include?('"value":"compat-objectspace"')
ObjectSpace.trace_object_allocations_clear
p ObjectSpace.allocation_sourcefile(literal), ObjectSpace.allocation_generation(text)

# Output destinations and JSON control characters.
escaped = "a\"b\\c\t\n\r\0"
file = ObjectSpace.dump(escaped, output: :file)
begin
  file.rewind
  p file.class, JSON.parse(file.read)["value"] == escaped
  file.rewind
  file.truncate(0)
  p ObjectSpace.dump([obj], output: file).equal?(file)
  file.rewind
  info = JSON.parse(file.read)
  p info.values_at("type", "length"), info["references"].size
ensure
  file.close
  File.unlink(file.path)
end
p [true, false, nil, 42, :hello].map { |v| JSON.parse(ObjectSpace.dump(v)) }
begin
  ObjectSpace.dump_all(output: :unknown)
rescue ArgumentError => e
  p e.message
end

counts = {before: 42}
p ObjectSpace.count_objects_size(counts).equal?(counts)
p counts[:before], counts[:TOTAL] > counts[:T_STRING], counts[:T_ARRAY] > 0
p ObjectSpace.count_symbols.keys.sort

# The map owns the native table. A heap dump identifies the payload, and
# memory accounting includes its table without following the stored values.
keys = Array.new(64) { Object.new }
[ObjectSpace::WeakMap, ObjectSpace::WeakKeyMap].each do |klass|
  map = klass.new
  before = ObjectSpace.memsize_of(map)
  keys.each { |key| map[key] = true }
  p ObjectSpace.memsize_of(map) > before
  p JSON.parse(ObjectSpace.dump(map)).values_at("type", "struct")
end
