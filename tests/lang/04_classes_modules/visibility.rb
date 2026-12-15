def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class V
  def pub = [priv, prot_call(self)]
  def prot_call(o) = o.prot
  protected def prot = :prot
  private
  def priv = :priv
  public
  def pub2 = :pub2
  private attr_reader :hidden
end
t { [V.new.pub, V.new.pub2, V.public_instance_methods(false).sort, V.private_instance_methods(false).sort, V.protected_instance_methods(false)] }
t { V.new.priv }
t { V.new.prot }
t { V.new.hidden }
t { [V.new.respond_to?(:priv), V.new.respond_to?(:priv, true), V.new.send(:priv), V.new.public_send(:pub2)] }
t { V.new.public_send(:priv) }
class V; public :priv; end
t { V.new.priv }
class W; def self.make = new; private_class_method :new; end
t { [W.make.class] }
t { W.new }
class X1; def a = 1; alias_method :b, :a; alias c a; undef_method :a; end
t { [X1.new.b, X1.new.c, X1.new.respond_to?(:a), X1.instance_methods(false).sort] }
t { X1.new.a }
class X2; def m = 1; end; class X3 < X2; undef_method :m; end
t { X3.new.m }
class X4 < X2; remove_method :m rescue p $!.class; end
t { X4.new.m }
