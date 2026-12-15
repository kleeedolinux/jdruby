# Ordering of const_added / inherited / method_added / included / extended / prepended /
# singleton_method_added / const_missing hooks (compare jdruby with the reference).
$log = []
class Module
  def const_added(n) = ($log << [:const_added, self, n])
end
class Base
  def self.inherited(k) = ($log << [:inherited, self, k.name])
  def self.method_added(m) = ($log << [:method_added, self, m])
  def self.singleton_method_added(m) = ($log << [:sm_added, self, m])
end
class Sub < Base
  def foo; end
  def self.bar; end
  K = 1
end
module Mx
  def self.included(b) = $log << [:included, self, b]
  def self.extended(b) = $log << [:extended, self, b]
  def self.prepended(b) = $log << [:prepended, self, b]
  def self.append_features(b) = ($log << [:append_features, self, b])
end
class Sub; include Mx; prepend Mx; end
Object.new.extend(Mx)
module Outer; module Inner; end; end
Outer.const_set(:Dyn, 2)
Outer.autoload(:Lazy, "/nonexistent")
X2 = Class.new(Base)
class Sub
  def self.const_missing(n) = ($log << [:const_missing, self, n]; 7)
end
Sub::Nope
Sub.class_eval { Nope2 } rescue $log << [:nameerror]
$log.each { p _1 }
