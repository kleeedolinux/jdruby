def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class Rec
  def initialize = @calls = []
  attr_reader :calls
  def method_missing(name, *args, **kw, &blk)
    return super unless name.start_with?("rec_")
    @calls << [name, args, kw, blk&.call]
    self
  end
  def respond_to_missing?(name, include_private = false) = name.start_with?("rec_") || super
end
t { r = Rec.new.rec_a(1).rec_b(k: 2) { :blk }; r.calls }
t { [Rec.new.respond_to?(:rec_x), Rec.new.respond_to?(:other), Rec.new.method(:rec_q).call(5).calls] }
t { Rec.new.unknown }
t { Rec.new.public_send(:rec_z, 1).calls }
class Proxy < BasicObject
  def initialize(t) = @t = t
  def method_missing(n, *a, &b) = @t.__send__(n, *a, &b)
  def respond_to_missing?(n, p = false) = @t.respond_to?(n, p)
end
t { [Proxy.new([3, 1, 2]).sort, Proxy.new("abc").upcase, Proxy.new({a: 1})[:a]] }
class NoMM; end
t { NoMM.new.zork(1) }
t { nil.zork }
