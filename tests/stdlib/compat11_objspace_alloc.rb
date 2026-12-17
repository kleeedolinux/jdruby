# compat11: ObjectSpace.trace_object_allocations records objects made by #new
require "objspace"
class AllocC11; end
o = nil
ObjectSpace.trace_object_allocations do
  o = Object.new
  $a = AllocC11.new
end
# (class_path / method_id: CRuby 4.0 elides the Class#new frame, jdruby keeps it)
p File.basename(ObjectSpace.allocation_sourcefile(o)), ObjectSpace.allocation_sourceline(o)
p ObjectSpace.allocation_generation(o).is_a?(Integer), ObjectSpace.allocation_sourceline($a)
x = Object.new
p ObjectSpace.allocation_sourcefile(x)
[nil, 42, :foo].each { |i| p ObjectSpace.allocation_class_path(i) }
ObjectSpace.trace_object_allocations_start
y = Object.new
ObjectSpace.trace_object_allocations_stop
ObjectSpace.trace_object_allocations_stop
p ObjectSpace.allocation_sourceline(y)
ObjectSpace.trace_object_allocations_clear
p ObjectSpace.allocation_sourceline(y)
