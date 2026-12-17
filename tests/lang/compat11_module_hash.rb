# compat11: method_removed/undefined hooks, class_variables(false), module_eval block+args,
# public_instance_method visibility, Hash#assoc ==, initialize returns self, Hash.new unknown
# keyword, rehash on frozen, fetch block+default warning
$log = []
m = Module.new do
  def self.method_removed(n) = $log << [:rm, n]
  def self.method_undefined(n) = $log << [:undef, n]
  def a; end
  def b; end
  remove_method :a
  undef_method :b
end
o = Object.new
def o.singleton_method_removed(n) = $log << [:srm, n]
def o.x; end
o.singleton_class.send(:remove_method, :x)
p $log
class CV1; @@a = 1; end
class CV2 < CV1; @@b = 2; end
p CV2.class_variables(false), CV2.class_variables.sort
begin
  Module.new.module_eval("1") { 2 }
rescue ArgumentError => e
  p e.message
end
class PIM
  def pub; end
  private def priv; end
  protected def prot; end
end
p PIM.public_instance_method(:pub).name
[:priv, :prot].each do |n|
  begin
    PIM.public_instance_method(n)
  rescue NameError => e
    p e.message
  end
end
h = {1.0 => :v, "pear" => :red}
p h.assoc(1), h.assoc("pear")
ih = {}.compare_by_identity
ih["pear".dup] = :red
ih["pear".dup] = :green
p ih.assoc("pear")
x = {}
p x.send(:initialize).equal?(x)
begin
  Hash.new(foo: 1)
rescue ArgumentError => e
  p e.message
end
p Hash.new(capacity: 3)
begin
  {}.freeze.rehash
rescue FrozenError => e
  p e.class
end
$stderr = $stdout
p({}.fetch(:a, 1) { 2 })
