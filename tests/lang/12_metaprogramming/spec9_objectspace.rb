# spec9: ObjectSpace.each_object / count_objects
class OSProbe; end
keep = Array.new(3) { OSProbe.new }
n = ObjectSpace.each_object(OSProbe) { |o| raise "bad" unless o.is_a?(OSProbe) }
p n >= 3, keep.size
p ObjectSpace.each_object(OSProbe).is_a?(Enumerator)
p ObjectSpace.each_object(OSProbe).count >= 3
mod = Module.new
klasses = Array.new(2) { Class.new { include mod } }
p ObjectSpace.each_object(Class).select { |c| c < mod }.size
sub = Class.new(OSProbe)
p ObjectSpace.each_object(OSProbe.singleton_class).include?(sub)
p((ObjectSpace.each_object(Object) { }) > 100)
begin
  ObjectSpace.each_object(1) { }
rescue TypeError => e
  p e.class
end
h = ObjectSpace.count_objects
p h[:TOTAL].is_a?(Integer), h[:T_STRING].is_a?(Integer), h.keys.first(2)
h2 = {}
p ObjectSpace.count_objects(h2).equal?(h2)
p klasses.size
