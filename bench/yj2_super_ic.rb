# yj2: super cache + const IC extra invalidation cases (output must match CRuby)
r = []
class P0; def m(*a, **k, &b) = [:p0, a, k, b&.call]; end
class C0 < P0; def m(*a, **k, &b) = super; end
class D0 < C0; def m(x = 1, *a, k: 2, &b) = [:d0, super(x, *a, k: k, &b)]; end
3.times { r << C0.new.m(1, z: 2) { 3 } << D0.new.m(5) }
module Pm; def m(*a, **k, &b) = [:pm, super]; end
P0.prepend(Pm); 3.times { r << C0.new.m(1) }
module Im; def m(*a, **k, &b) = [:im, super]; end
C0.include(Im); 3.times { r << C0.new.m(2) }
class P0; def m(*a, **k, &b) = :p0_redef; end
3.times { r << C0.new.m }
class P0; remove_method :m; end
module Pm; remove_method :m; end
3.times { r << (C0.new.m rescue :nomethod) }
class P0; def method_missing(n, *a) = [:mm, n, a]; end
3.times { r << C0.new.m(9) }
o = C0.new; def o.m(*a, **k, &b) = [:single, super]; 3.times { r << o.m(1) }
class C0; def each_m = [1, 2].map { |x| m(x) }; end
3.times { r << C0.new.each_m }
module Ref; refine(P0) { def m(*a, **k, &b) = :refined } end
class RC < P0; def m(*a) = [:rc, super]; end
3.times { r << RC.new.m }
using Ref
3.times { r << RC.new.m }
200.times { k = Class.new(C0) { def m(*a) = [:anon, super] }; r << k.new.m(3) if _1 % 50 == 0 }
GC.start
3.times { r << C0.new.m(4) }
# constants: prepend / include into the scoped base, refinement-free scopes
module Cb; X = :cb; end
class Base; end
def bx = Base::X rescue :ne
r << bx
Base.prepend(Cb); 3.times { r << bx }
module Ci; X = :ci; end
Base.include(Ci); 3.times { r << bx }
class Base; X = :own; end
3.times { r << bx }
Base.send(:remove_const, :X); 3.times { r << bx }
module RefC; refine(Base) { def kx = Base::X } end
using RefC
3.times { r << Base.new.kx }
r.each_with_index { |x, i| puts "#{i} #{x.inspect}" }
