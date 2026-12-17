# compat11: Kernel#Array TypeError, clone(freeze: 1), public_method + respond_to_missing?, Process.exit!
o = Object.new
def o.to_a; "x"; end
begin
  Array(o)
rescue TypeError => e
  p e.message
end
n = Object.new
def n.to_a; nil; end
p Array(n).size
begin
  Object.new.clone(freeze: 1)
rescue ArgumentError => e
  p e.message
end
begin
  1.clone(freeze: "x")
rescue ArgumentError => e
  p e.message
end
class RM
  def respond_to_missing?(n, priv) = priv ? n == :hid : n == :pub
  def method_missing(n, *a) = n
end
p RM.new.public_method(:pub).call
begin
  RM.new.public_method(:hid)
rescue NameError => e
  p e.class
end
p RM.new.method(:hid).call
p Process.respond_to?(:exit!), Process.public_methods.include?(:exit!)
p Process.respond_to?(:abort)
begin
  $stderr = File.open(File::NULL, "w")
  Process.abort("bye")
rescue SystemExit => e
  $stderr = STDERR
  p e.status, e.message
end
