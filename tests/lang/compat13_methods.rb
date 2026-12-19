module C13Base
  private def read(value) = [:base, value]
end
module C13Mixin
  private def read(value, scale: 1)
    [:original, super(value * scale)]
  end
end
class C13Reader
  include C13Base
  include C13Mixin
  public :read
  alias_method :saved, :read
end
obj = C13Reader.new
old = obj.method(:read)
p [old.owner, old.arity, old.parameters, old.super_method.owner]
p [obj.read(3, scale: 2), obj.saved(4, scale: 3)]
[:read, :saved].each do |name|
  m = C13Reader.instance_method(name)
  p [m.owner, m.super_method.owner, m.bind(obj).call(3)]
end
module C13Mixin
  private def read(value, scale: 1)
    [:new, super(value * scale)]
  end
end
p [obj.read(3), obj.saved(3), old.call(3)]
p [C13Reader.private_method_defined?(:read), C13Mixin.private_method_defined?(:read)]

class C13Proxy
  def respond_to_missing?(name, priv) = [:one, :two].include?(name)
  def method_missing(name, *args) = [name, args]
end
proxy = C13Proxy.new
p [proxy.method(:one) == proxy.method(:one), proxy.method(:one) == proxy.method(:two)]
p proxy.method(:two).call(:arg)

class C13Protected
  protected def secret = :value
  def check
    [secret, (tap(&:secret) rescue $!.class), (public_send(:secret) rescue $!.class)]
  end
end
p C13Protected.new.check
p :read.to_proc.call(obj, 4, scale: 3)
[[Float, :to_int, :to_i], [Integer, :magnitude, :abs], [Integer, :next, :succ],
 [String, :intern, :to_sym], [Symbol, :size, :length]].each do |klass, a, b|
  p klass.instance_method(a) == klass.instance_method(b)
end

module C13Overlay
  def note = [:overlay, super]
end
class C13Page
  def note = :page
end
class C13Book
  include C13Overlay
end
page = C13Page.new
overlay = C13Book.instance_method(:note)
p overlay.to_s.start_with?("#<UnboundMethod: C13Overlay#note")
p [overlay.bind_call(page), overlay.bind(page).super_method&.owner, page.note]
def page.mark = :marked
single = page.method(:mark).unbind
[single, C13Page.instance_method(:note)].each do |meth|
  p [:bind, :bind_call].map { |op| begin meth.send(op, Object.new); :unexpected; rescue TypeError => e; e.message; end }
end
p single.bind_call(page)
