# Ractor identity follows the originating thread, including in Fibers.
Warning[:experimental] = false
Thread.report_on_exception = false
class Ractor
  attr_accessor :field
  def assign
    @field = "changed"
  end
  def read
    @field
  end
end
r = Ractor.new {}
r.field = +"main"
p Ractor.new(r) { |handle|
  [:read, :assign, :field, :field=, :remove_instance_variable].map do |operation|
    begin
      case operation
      when :field= then handle.field = "changed"
      when :remove_instance_variable then handle.remove_instance_variable(:@field)
      else handle.__send__(operation)
      end
    rescue Ractor::IsolationError => e
      [e.class, e.message]
    end
  end
}.value
p [r.read, r.field, r.instance_variables]

klass = Class.new
klass.define_method(:local) { :main }
klass.alias_method(:also_local, :local)
klass.define_method(:shared, Ractor.shareable_proc { :everywhere })
p Ractor.new(klass) { |k|
  k.define_method(:child) { :child }
  results = [:local, :also_local, :shared, :child].map do |m|
    begin
      k.new.public_send(m)
    rescue RuntimeError => e
      [e.class, e.message]
    end
  end
  results << Thread.new { Fiber.new { k.new.child }.resume }.value
}.value
GC.start
p klass.new.local
begin
  klass.new.child
rescue RuntimeError => e
  p [e.class, e.message]
end
p Ractor.new(klass) { |k|
  begin
    k.new.child
  rescue RuntimeError => e
    [e.class, e.message]
  end
}.value
