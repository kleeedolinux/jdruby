# activesupport failures reduced (std12). Each line prints the CRuby 4.0 result.
# 1. Object.const_get("") / ("::") raise NameError (inflector constantize, 2 F)
p((Object.const_get("") rescue $!.class))
p((Object.const_get("::") rescue $!.class))
# 2. Hash subclass with [] (deep_mergeable OtherWrapper[...], 2 E): class-level [] on a
#    class that only `include`s a module defining self.[] via `extend`? see below
module DM
  def self.included(b) = b.extend(CM)
  module CM
    def [](h) = new(h)
  end
end
class W
  include DM
  def initialize(h) = @h = h
end
class OW < W; end
p OW[{a: 1}].class
# 3. Module#concerning / class_methods: const_defined?(:ClassMethods) on a class that
#    gets ClassMethods via a concern (concerning_test, 2 F)
module Cn
  def self.included(b)
    b.const_set(:ClassMethods, Module.new) unless b.const_defined?(:ClassMethods, false)
  end
end
class Foo; include Cn; end
p Foo.const_defined?(:ClassMethods)
# 4. $~ visible to a block via set_block_back_references (safe_buffer_test, 1 E)
def sbr(block, md) = block.binding.eval("proc { |m| $~ = m }").call(md)
pr = proc { $1 }
"abc".sub(/(b)/) { sbr(pr, $~); pr.call }
p(("abc".sub(/(b)/) { sbr(pr, $~); pr.call + "!" } rescue $!.class))
