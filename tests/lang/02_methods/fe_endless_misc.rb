def sq(x) = x * x
def greet(name = "you") = "hi #{name}"
def pred?(x) = x > 0
def self.cls_m = :cls
def with_rescue(x) = Integer(x) rescue -1
p sq(4), greet, greet("a"), pred?(-1), cls_m, with_rescue("z"), with_rescue("3")
class E
  def initialize(v) = @v = v
  def v = @v
  def ==(o) = o.v == v
  def to_s = "E(#{@v})"
  def inspect = "#<E #{@v}>"
  private def secret = 1
  protected def prot = 2
  def call_prot(o) = o.prot
  public
  def pub = secret
end
e = E.new(3)
p e.v, e == E.new(3), "#{e}", e, e.pub, e.call_prot(E.new(1))
begin
  e.secret
rescue NoMethodError => x
  p x.message
end
begin
  e.prot
rescue NoMethodError => x
  p x.message
end
r = def defined_name = 1
p r
p (def a_meth; end)
class E
  private
  def hidden = 1
  public def visible = hidden
end
p E.new(0).visible, E.private_instance_methods(false).sort
module Util
  module_function
  def helper = :help
end
p Util.helper
class << e
  def single = :single
end
p e.single, e.singleton_methods
def opt_kw(a, b: a * 2) = [a, b]
p opt_kw(1), opt_kw(1, b: 0)
def ret_in_block = [1, 2, 3].each { |x| return x * 100 if x == 2 }
p ret_in_block
def multi_ret = [1, 2]
q, w = multi_ret
p q, w
def deep(n) = n.zero? ? 0 : 1 + deep(n - 1)
p deep(500)
def kw_splat_only(**kw) = kw
p kw_splat_only, kw_splat_only(a: 1, "b": 2)
p method(:sq).owner, method(:sq).name, method(:greet).arity
p __method__.inspect
def mname = __method__
alias mname2 mname
p mname, mname2
p [1, 2, 3].sum.then { _1 * 2 }
def bang!(x) = x.upcase!
s = +"abc"
bang!(s)
p s
