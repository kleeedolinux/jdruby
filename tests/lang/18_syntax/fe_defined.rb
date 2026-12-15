x = 1
@iv = 2
$gv = 3
class DC
  @@cv = 1
  def self.cv = defined?(@@cv)
  def m = 1
  def priv_test = defined?(pm)
  private def pm = 1
end
p defined?(x), defined?(y), defined?(@iv), defined?(@nope), defined?($gv), defined?($nope)
p defined?(DC), defined?(Nope), defined?(DC::Nope), defined?(String.new), defined?(String.zork)
p defined?(puts), defined?(self), defined?(nil), defined?(true), defined?(1 + 1), defined?(x = 2)
p defined?(yield), defined?(super), DC.cv, defined?(DC.new.m), defined?(DC.new.pm), DC.new.priv_test
p defined?([1, 2]), defined?({}), defined?(1..2), defined?("s"), defined?(:s), defined?(/r/)
p defined?(x += 1), defined?(@iv ||= 1), defined?(a && b), defined?(!x), defined?(::String)
p defined?(Object.new.foo.bar), defined?(-> {}), defined?(__method__), defined?(DC::new)
def blk_def = defined?(yield)
p blk_def, blk_def {}
class DS < DC
  def m = defined?(super)
  def n = defined?(super)
end
p DS.new.m, DS.new.n
p defined?($1), defined?($~), defined?($&)
"ab" =~ /(a)/
p defined?($1), defined?($2), defined?($&)
p defined?(@@nope)
p defined?(Integer(1)), defined?(p)
