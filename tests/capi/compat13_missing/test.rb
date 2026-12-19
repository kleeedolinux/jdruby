require "compat13_missing"

obj = C13Missing.new
[:missing, :also_missing, :missing_direct].each do |name|
  p [name, obj.respond_to?(name), obj.respond_to?(name, true), C13Missing.method_defined?(name)]
  p [obj.method(name).arity, obj.method(name).parameters, obj.method(name).to_proc.arity]
  [[], [1], [1, 2]].each do |args|
    obj.public_send(name, *args)
  rescue NotImplementedError, ArgumentError => e
    p [e.class, e.message]
  end
end
[-2**31 - 1, -2**31, 2**31 - 1, 2**31].each do |n|
  p obj.as_int(n)
rescue RangeError => e
  p [e.class, e.message]
end
h = {}
GC.start
obj.fallback(h, ["default".dup])
GC.start(full_mark: false)
p [h[:absent], h.default, h.empty?]
