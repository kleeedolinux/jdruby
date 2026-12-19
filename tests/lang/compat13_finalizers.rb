# Keep the objects alive until shutdown. CRuby may run unreachable objects'
# finalizers earlier depending on what the conservative scan finds.
objects = [Object.new, Object.new, Object.new]
handler = proc { |id| puts "finalized" if id.is_a?(Integer) }
first = ObjectSpace.define_finalizer(objects[0], handler)
again = ObjectSpace.define_finalizer(objects[0], handler.dup)
p [first.frozen?, first[1].equal?(handler), again[1].equal?(handler)]
objects << objects[0].dup << objects[0].clone
ObjectSpace.define_finalizer(objects[1], proc { puts "removed" })
p ObjectSpace.undefine_finalizer(objects[1]).equal?(objects[1])
ObjectSpace.define_finalizer(objects[2]) do
  ObjectSpace.define_finalizer(Object.new, proc { puts "nested" })
end
objects[0].freeze
begin
  ObjectSpace.undefine_finalizer(objects[0])
rescue FrozenError
  puts "frozen"
end
GC.start
at_exit { objects.size }
