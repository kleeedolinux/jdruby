# bindex Exception#bindings: which frames / locals the debug-inspector bindings see
require "bindex"
class Foo
  def bar(arg)
    local = arg * 2
    raise ArgumentError, "boom #{local}"
  end
end
def outer
  outer_local = :here
  Foo.new.bar(21)
end
begin
  outer
rescue => e
  e.bindings.first(4).each { |b| p [b.receiver.class, b.local_variables, b.source_location&.last] }
end
