class V
  def pub = [priv, self.priv2]
  private
  def priv = :priv
  def priv2 = :priv2
  public
  def call_prot(o) = o.prot
  protected def prot = :prot
  private attr_accessor :hidden
  def set_hidden(v)
    self.hidden = v
    hidden
  end
end
v = V.new
p v.pub, v.call_prot(V.new), v.set_hidden(3), v.send(:priv), v.public_send(:pub)
begin
  v.public_send(:priv)
rescue NoMethodError => e
  p e.message
end
p v.respond_to?(:priv), v.respond_to?(:priv, true), V.private_method_defined?(:priv)
class V
  public :priv
end
p v.priv
p v.method(:pub).call, v.public_method(:pub).arity
p 1.send(:+, 2), "a".__send__(:upcase), [1, 2].send(:map) { _1 + 1 }
m = :upcase
p "x".send(m), "x".then(&m)
class Dyn
  [:a, :b].each_with_index { |n, i| define_method("get_#{n}") { i } }
  define_method(:with_args) { |x, y = 2, *r, k: 1, &b| [x, y, r, k, b&.call] }
end
p Dyn.new.get_a, Dyn.new.get_b, Dyn.new.with_args(1), Dyn.new.with_args(1, 3, 4, k: 5) { :b }
p Dyn.instance_method(:with_args).arity, Dyn.public_instance_methods(false).sort
class Ghost
  def method_missing(n, *a, &b)
    n.to_s.start_with?("ghost_") ? [n, a, b&.call] : super
  end
  def respond_to_missing?(n, ip = false) = n.to_s.start_with?("ghost_") || super
end
g = Ghost.new
p g.ghost_x(1) { 2 }, g.respond_to?(:ghost_y), g.method(:ghost_z).call
begin
  g.other
rescue NoMethodError => e
  p e.message[0, 25], e.name
end
o = Object.new
o.instance_variable_set(:@x, 5)
p o.instance_variable_get(:@x), o.instance_variables
p 5.public_send(:between?, 1, 10)
p Kernel.respond_to?(:puts, true), Object.private_method_defined?(:puts)
class Chain
  def initialize = @ops = []
  def add(x) = (@ops << x; self)
  def ops = @ops
end
p Chain.new.add(1).add(2).ops
p Chain.new
  .add(3)
  .add(4)
  .ops
p Chain.new.
  add(5).
  ops
