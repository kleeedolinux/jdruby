# ActiveRecord relation/delegation.rb:70 `class GeneratedRelationMethods < Module` +
# `GeneratedRelationMethods.new.generate_method(...)`: instances of a Module subclass must
# have that class. CRuby: [GM, true, :hi, "x"]
class GM < Module
  def gen(n) = define_method(n) { "x" }
end
m = GM.new
m.gen(:hi)
class C; end
C.include(m)
p [m.class, m.is_a?(GM), m.instance_methods.first, C.new.hi]
class GC2 < Class; end rescue p $!.class
