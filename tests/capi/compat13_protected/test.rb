require "compat13_protected"

def error_after_pause(label, &pause)
  C13Protected.defer(-> { raise ArgumentError, label }, pause)
rescue ArgumentError => e
  [e.class, e.message]
end

# Jump in creation order while the other Fiber still has a live C frame.
fibers = %w[first second].map do |label|
  Fiber.new { error_after_pause(label) { Fiber.yield label } }
end
p fibers.map(&:resume)
GC.start
p fibers.map(&:resume)

# The first Thread must retrieve its own exception even if another Thread
# entered rb_protect between the save and rb_jump_tag.
ready = Queue.new
gates = [Queue.new, Queue.new]
threads = %w[left right].each_with_index.map do |label, i|
  t = Thread.new do
    error_after_pause(label) do
      ready << label
      gates[i].pop
    end
  end
  ready.pop
  t
end
threads.each_with_index do |t, i|
  GC.start
  gates[i] << true
  p t.value
end

def nonlocal(label)
  catch(:tag) do
    C13Protected.defer(-> { throw :tag, [label, "value"] }, -> { Fiber.yield :ready })
    :missed
  end
end
fibers = [:outer, :inner].map { |label| Fiber.new { nonlocal(label) } }
p fibers.map(&:resume)
GC.start
p fibers.map(&:resume)
p $!
