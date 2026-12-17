# compat11: rpartition(re) sets $~, partition to_str once, included_modules of a module,
# singleton_class of a deduplicated String, nil.to_c
p "hello!".rpartition(/l./), $~[0]
p "hello".rpartition(/z/), $~
calls = 0
o = Object.new
o.define_singleton_method(:to_str) { calls += 1; "l" }
p "hello".partition(o), "hello".rpartition(o), calls
module IMx; end
module IMy; include IMx; end
p IMx.included_modules, IMy.included_modules
begin
  (-"compat11 string").singleton_class
rescue TypeError => e
  p e.message
end
s = +"compat11 other"
p s.singleton_class.inspect.start_with?("#<Class:")
p nil.to_c
$stderr = $stdout
class SetSub < Set; end
p [1, 2].to_set(SetSub).class, (1..3).to_set { |x| x * x }, [3, 1].to_set
p [4, 1, 3, 2].each.minmax_by.size
