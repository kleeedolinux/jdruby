# repro (std11): small core-class differences behind activesupport suite failures.
# Each line prints the CRuby 4.0 value in the trailing comment.
def t = (yield rescue $!)
# 1 message_pack_serializer_test: Regexp#to_s of a regexp that is a single group
p Regexp.new(/.*/m.to_s).to_s                          # "(?m-ix:.*)"
# 2 load_error_test: LoadError#path for a failed load
begin; load "nor/this/one.rb"; rescue LoadError => e; p e.path; end   # "nor/this/one.rb"
# 3 range_ext_test: Range of objects whose <=> is defined through coerce/Numeric
require "date"
p t { (DateTime::Infinity.new..DateTime::Infinity.new).class }  # Range
p t { (DateTime.new..DateTime::Infinity.new).class }            # Range
#   root cause: Rational#<=> ignores other.coerce (Integer/Float use it)
class X < Numeric; def coerce(o) = [o, 1.0 / 0]; end
p(Rational(1, 2) <=> X.new)                                     # -1
# 4 safe_buffer_test (block.binding / $~ in a block passed through super): see cg15
class SB < String
  def sub(*a, &b) = super(*a) { |*m| b.binding.eval("proc { |md| $~ = md }").call($~); b.call(*m) }
end
p t { SB.new("foo123").sub(/([a-z]+)([0-9]+)/) { $2 + $1 } }  # "123foo"
