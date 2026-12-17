# cg32: methods of a REQUIRED file are lazy-def stubs (no IFunc until used):
# every reflection path must see the same method as CRuby.
require "tmpdir"
dir = Dir.mktmpdir("cg32_stub")
File.write(File.join(dir, "cg32_stub_lib.rb"), <<~'RUBY')
  class CgBase
    def greet(who, punct = "!") = "hi #{who}#{punct}"
    def sup(x) = x * 2
  end
  class CgStub < CgBase
    def foo(a, b = 1, *r, k:, o: 2, **kw, &blk) = [a, b, r, k, o, kw]
    def bar = :bar
    def sup(x) = super + 1
    def self.cls(x, y) = x + y
    def never_called(p, q:) = p
    alias baz bar
    alias_method :quux, :never_called
    def mm(*) = :mm
    protected def prot = :prot
    private def priv = :priv
  end
RUBY
require File.join(dir, "cg32_stub_lib")

um = CgStub.instance_method(:foo)
p um.arity, um.parameters, um.name, um.owner
p CgStub.instance_method(:never_called).arity, CgStub.instance_method(:never_called).parameters
p CgStub.instance_method(:quux).parameters, CgStub.instance_method(:quux).name, CgStub.instance_method(:quux).original_name
p File.basename(um.source_location[0]), um.source_location[1]
p File.basename(CgStub.instance_method(:never_called).source_location[0]), CgStub.instance_method(:never_called).source_location[1]
p CgStub.method(:cls).arity, CgStub.method(:cls).parameters, CgStub.cls(1, 2)
p CgStub.instance_method(:baz) == CgStub.instance_method(:bar), CgStub.instance_method(:baz).hash == CgStub.instance_method(:bar).hash
p CgStub.instance_method(:bar).eql?(CgStub.instance_method(:bar)), CgStub.instance_method(:bar) == CgStub.instance_method(:foo)
o = CgStub.new
p o.baz, o.bar, o.sup(3), o.greet("x"), o.foo(1, k: 3, z: 4)
p o.respond_to?(:never_called), o.respond_to?(:priv), o.respond_to?(:prot), CgStub.private_method_defined?(:priv)
p CgStub.instance_method(:greet).owner, CgStub.instance_method(:sup).super_method.owner
p CgStub.instance_method(:bar).bind_call(o), o.method(:foo).to_proc.arity, o.method(:greet).unbind.bind(o).call("y", "?")
class CgOther < CgStub; end
CgOther.define_method(:dm, CgStub.instance_method(:mm))
begin
  Class.new.send(:define_method, :dm2, CgBase.instance_method(:greet))
rescue TypeError => e
  p e.class
end
p CgOther.new.dm(1, 2)
p CgOther.instance_method(:dm).arity, CgOther.instance_method(:dm).parameters
p CgStub.public_instance_methods(false).sort, CgStub.instance_methods(false).size
p (o.method(:never_called).inspect =~ /never_called\(p, q:\)/) ? :insp_ok : o.method(:never_called).inspect
GC.start
p CgStub.instance_method(:quux).arity, o.quux(5, q: 1)
