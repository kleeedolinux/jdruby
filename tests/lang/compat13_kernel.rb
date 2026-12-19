autoload_owner = Class.new do
  def register
    autoload :C13Waiting, "c13_waiting"
    autoload? :C13Waiting
  end
end
p [autoload_owner.new.register, autoload_owner.autoload?(:C13Waiting), Object.autoload?(:C13Waiting)]
copy = autoload_owner.dup
copy.send(:remove_const, :C13Waiting)
p [copy.autoload?(:C13Waiting), autoload_owner.autoload?(:C13Waiting)]
mod = Module.new
mod.autoload :C13Other, "c13_other"
p mod.dup.autoload?(:C13Other)

begin
  raise "first"
rescue => error
  error.set_backtrace(nil)
  p [error.backtrace, error.backtrace_locations&.map(&:lineno)]
  begin
    raise error
  rescue => raised
    p [raised.equal?(error), raised.backtrace.class, raised.backtrace_locations.class]
    raised.set_backtrace(["custom"])
    p [raised.backtrace, raised.backtrace_locations&.map(&:lineno)]
  end
end

class C13RandPoint < Struct.new(:x)
  def <=>(other) = x <=> other.x
  def -(other) = x - other.x
  def +(delta) = self.class.new(x + delta)
end
[1, 1.0].each do |x|
  value = rand(C13RandPoint.new(x)...C13RandPoint.new(x * 5))
  p [value.class, value.x.class, value.x >= x && value.x < 5 * x]
end

saved_output = $stdout
output = Object.new
def output.write(*parts)
  (@writes ||= []).concat(parts)
end
begin
  $stdout = output
  result = printf("%s-%02d", "x", 7)
ensure
  $stdout = saved_output
end
p [result, output.instance_variable_get(:@writes)]
