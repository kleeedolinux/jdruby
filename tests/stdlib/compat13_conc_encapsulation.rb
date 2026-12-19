# Shared handles do not expose the mutable state of another Ractor.
Warning[:experimental] = false

port = Ractor::Port.new
port << [+"only owner"]
p [port.instance_variables, port.instance_variable_get(:@q), port.instance_variable_get(:@owner)]
other = Ractor.new(port) do |handle|
  [handle.instance_variables, handle.instance_variable_get(:@q).nil?]
end
p [other.value, port.receive]
begin
  port.dup
rescue TypeError => e
  p [e.class, e.message]
end
port << :through_port
GC.start
p port.receive
port.close
p port.closed?

source = Ractor.new do
  Ractor[:private] = [1]
  Thread.new { [+"result"] }.value
end
source.join
p source.instance_variables
p %i[@__thread @__locals @__value @__exc].map { |ivar| source.instance_variable_get(ivar).nil? }
successor = Ractor.new(source) do |actor|
  v = actor.value
  GC.start
  [v, actor.value.equal?(v)]
end
p successor.value
begin
  source.value
rescue Ractor::Error => e
  p e.class
end

# Caller ivars remain ordinary ivars, even with internal-looking names.
local = Ractor.new { :ok }
local.instance_variable_set(:@__value, :custom)
p [local.value, local.instance_variable_get(:@__value), local.instance_variables]
p ObjectSpace.respond_to?(:__jd_move, true)
