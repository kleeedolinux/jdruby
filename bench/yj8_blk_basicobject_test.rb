# yj8: lazy &blk read from an inner block when self has no Kernel (BasicObject,
# method_missing proxies, instance_exec receivers). Output must equal CRuby's.
C = Class.new(BasicObject) do
  def each(*, &blk)
    out = []
    [1, 2].each { |p| out << p if blk }
    out
  end
  def give(&blk) = [3].map { |x| blk ? blk.call(x) : x }
  def nested(&blk) = [1].map { |x| [2].map { |y| blk ? blk.(x + y) : :none } }
end
o = C.new
r = []
::Kernel.p(o.each { |x| r << x }, o.each)
::Kernel.p(o.give { |x| x * 2 }, o.give)
::Kernel.p(o.nested { |z| z * 10 }, o.nested)

class Proxy < BasicObject
  def initialize(t) = @t = t
  def method_missing(n, *a, &b) = ::Kernel.raise(::NoMethodError, "mm #{n}")
  def respond_to_missing?(*) = false
  def run(&blk) = [1, 2].map { |x| blk ? blk.call(x) : -x }
  def keep(&blk) = [0].map { blk }.first
end
pr = Proxy.new(1)
::Kernel.p(pr.run { |x| x + 100 }, pr.run)
k = pr.keep { :kept }
::Kernel.p(k.call, pr.keep)

class Host
  def go(&blk) = [5].map { |x| blk ? blk.call(x) : nil }
end
bo = BasicObject.new
h = Host.new
p(bo.instance_exec(h) { |hh| hh.go { |x| x * 3 } })
p(bo.instance_eval { [1].map { |x| x } })
def outer_m(&blk) = BasicObject.new.instance_exec { [7].map { |x| blk ? blk.(x) : 0 } }
p(outer_m { |x| x + 1 }, outer_m)

module Ref
  refine BasicObject do
    def __jd_outer_blk(*) = :refined
  end
end
using Ref
p(o.give { |x| x - 1 })
3.times { o.give { |x| x }; pr.run { |x| x } }
p :ok
