# Thread::Backtrace locations preserve the method definition across aliasing.
class ThreadOrigin
  def point
    1.times do
      1.times do
        return caller_locations(0, 1).first
      end
    end
  end
  alias mark point
end
loc = ThreadOrigin.new.mark
p [loc.label, loc.base_label, loc.absolute_path == File.realpath(__FILE__)]
p [Thread::Backtrace.class, Thread::Backtrace.limit, Thread::Backtrace.respond_to?(:new)]
p eval("caller_locations(0, 1).first.absolute_path", nil, "unloaded.rb")
p eval("caller_locations(0, 1).first.absolute_path", nil, __FILE__)
f = eval("-> { Thread.current.backtrace_locations(0, 1).first }", nil, __FILE__)
p [f.call.path, f.call.absolute_path]
begin
  eval('raise "evaluated"', nil, __FILE__)
rescue RuntimeError => e
  p [e.backtrace.first.include?(__FILE__), e.backtrace_locations.first.absolute_path]
end
p Kernel.instance_method(:tap).source_location.is_a?(Array)
tap do
  frame = caller_locations(1, 1).first
  p [frame.label, frame.base_label, frame.absolute_path]
end
