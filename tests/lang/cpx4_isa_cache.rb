# cpx4: ancestor-scan cache (Module#===, is_a?) and cached method-lookup misses
mods = (1..20).map { |i| Module.new }
Base = Class.new
mods.each { |m| Base.include(m) }
Sub = Class.new(Base)
late = Module.new
o = Sub.new
r = []
3.times { r << (late === o) << o.is_a?(late) << (mods[0] === o) << o.kind_of?(Comparable) }
Sub.include(late)
3.times { r << (late === o) << o.is_a?(late) }
late2 = Module.new
3.times { r << o.is_a?(late2) }
o.extend(late2)
r << o.is_a?(late2) << Sub.new.is_a?(late2)
Base.include(Comparable)
r << o.is_a?(Comparable) << (Comparable === Sub.new)
# anonymous classes created and dropped between GCs
50.times do
  c = Class.new(Sub)
  m = Module.new
  x = c.new
  r << (m === x) if x.is_a?(m)
  c.include(m)
  r << (m === x)
  GC.start if rand < 0 # keep the shape
end
GC.start
r << o.is_a?(late) << o.is_a?(mods[19])
p r.count(true), r.count(false)

# method lookup misses cached, then the method appears
class Probe; end
pr = Probe.new
a = []
3.times { a << pr.respond_to?(:zork) }
class Probe; def zork = :z; end
a << pr.respond_to?(:zork) << pr.zork
3.times { a << Probe.new.respond_to?(:quux) }
module Quux; def quux = :q; end
Probe.include(Quux)
a << Probe.new.respond_to?(:quux) << Probe.new.quux
s = Probe.new
a << s.respond_to?(:sing)
def s.sing = :s
a << s.respond_to?(:sing) << s.sing
module Ref; refine(Probe) { def refd = :r }; end
a << Probe.new.respond_to?(:refd)
using Ref
a << Probe.new.refd
class Probe; undef_method :zork; end
a << pr.respond_to?(:zork)
begin; pr.zork; rescue NoMethodError => e; a << e.name; end
class Probe; def method_missing(n, *) = n == :ghost ? :g : super; def respond_to_missing?(n, p = false) = n == :ghost || super; end
a << pr.respond_to?(:ghost) << pr.ghost
p a
