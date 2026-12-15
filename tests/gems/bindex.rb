# bindex (web-console): Exception#bindings via the debug inspector C API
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
  bs = e.bindings
  p bs.size > 1, bs.all? { |b| b.is_a?(Binding) }
  b = bs.first
  p b.local_variable_get(:local), b.local_variable_get(:arg), b.receiver.class
  o = bs.find { |x| x.local_variable_defined?(:outer_local) }
  p o&.local_variable_get(:outer_local), o&.eval("outer_local.to_s")
  p bs.first.source_location&.last.is_a?(Integer)
end
