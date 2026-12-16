# CRuby pushes no frame for Kernel#send / __send__ / public_send / Proc#call / Method#call
# (optimized calls): they never appear in caller / backtrace_locations.
# (ActiveSupport callbacks_test test_tidy_call_stack, backtrace_cleaner_test 8 F)
class K
  def a = caller(0, 3).map { _1[/'.*'/] }
end
k = K.new
p k.send(:a)
p k.__send__(:a)
p k.public_send(:a)
p proc { caller(0, 2).map { _1[/'.*'/] } }.call
p lambda { caller(0, 2).map { _1[/'.*'/] } }.()
p k.method(:a).call
p proc { caller_locations(0, 2).map(&:lineno) }.call
