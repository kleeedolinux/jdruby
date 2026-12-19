# Ruby 4 ports, Thread/Fiber ownership, copying, and shareability.
Warning[:experimental] = false
name = +"worker"
Fiber[:before] = :outer
actor = Ractor.new(name: name) do
  owner = Ractor.current
  initial = Fiber[:before]
  nested = Thread.new do
    Fiber.new(storage: nil) do
      [Ractor.current.equal?(owner), Thread.main != Thread.current, Thread.list.size]
    end.resume
  end
  [Ractor.current.name, Ractor.current.name.frozen?, initial,
   Thread.main.equal?(Thread.current), nested.value]
end
name.replace("parent")
p [Thread.list.size, actor.value, name]

port = Ractor::Port.new
p [port.frozen?, Ractor.shareable?(port)]
p Ractor.new(port) { |p|
  [:close, :receive].map do |method|
    begin
      p.public_send(method)
    rescue Ractor::Error => e
      [e.class, e.message]
    end
  end
}.value
port << nil << false
p [port.close.equal?(port), port.closed?, port.receive, port.receive]
begin
  Ractor.select(port)
rescue Ractor::ClosedError => e
  p [e.class, e.message]
end
begin
  Ractor.select(port, port)
rescue ArgumentError => e
  p [e.class, e.message]
end

ended_port = Ractor.new { Ractor::Port.new }.value
p ended_port.closed?
begin
  ended_port << :late
rescue Ractor::ClosedError
  p :closed
end

destination = Ractor::Port.new
original = []
original << original
hash = Hash.new(original)
hash[:alias] = original
destination << hash
copied = destination.receive
p [copied.default.equal?(copied[:alias]), copied.default.equal?(original),
   copied.default.first.equal?(copied.default)]
nested = [+"one"]
other = [nested, nested]
destination << other
result = destination.receive
p [result, result.first.equal?(result.last)]
destination.send([nested], move: true)
p destination.receive
begin
  nested.size
rescue Ractor::MovedError
  p :nested_moved
end

p Ractor.shareable?(Hash.new([]).freeze)
p Ractor.shareable?(proc {}.freeze)
p Ractor.shareable?(Hash.new { [] }.freeze)
class WithFreezeHook
  attr_reader :after
  def freeze
    @after = [+"post"]
    super
  end
  def marshal_dump
    raise "unexpected serialization"
  end
end
source = WithFreezeHook.new
copy = Ractor.make_shareable(source, copy: true)
p [source.frozen?, copy.frozen?, copy.after.frozen?, copy.after.first.frozen?, Ractor.shareable?(copy)]
class IgnoringFreeze
  def freeze = self
end
begin
  Ractor.make_shareable(IgnoringFreeze.new)
rescue Ractor::Error => e
  p [e.class, e.message]
end

factor = 6
fn = Ractor.shareable_lambda { |input| factor * input }
p [fn.lambda?, fn.frozen?, Ractor.shareable?(fn), Ractor.new(fn) { |f| f.call(7) }.value]
mutable = []
begin
  Ractor.shareable_proc { mutable }
rescue Ractor::IsolationError => e
  p e.class
end

Ractor[:keep] = nil
p Ractor.store_if_absent("keep") { raise "previously set" }
p Ractor.store_if_absent(:new_entry) { |*args| [args, Ractor.new { :ok }.value] }
key = Object.new
def key.to_str = "stored"
Ractor[key] = :coerced
p Ractor[:stored]

# The remote worker's SystemExit stays in the Ractor.
r = Ractor.new { Thread.new { exit 7 }.join }
begin
  r.join
rescue Ractor::RemoteError => e
  p [e.cause.class, e.cause.status, e.ractor.equal?(r)]
end

done = Ractor::Port.new
r = Ractor.new(done) do |p|
  ready = Thread::Queue.new
  Thread.new do
    ready << true
    sleep
  ensure
    p << :finished
  end
  ready.pop
  :complete
end
p [r.value, done.receive]
