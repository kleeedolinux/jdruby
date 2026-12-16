# string class_eval / module_eval / instance_eval see the caller's local variables
def m(key)
  c = Class.new
  r = c.class_eval <<-RUBY, __FILE__, __LINE__ + 1
    [key, defined?(key)]
  RUBY
  [r, c.module_eval("key.to_s * 2"), Object.new.instance_eval("key")]
end
p m(:a)
x = 5
p Class.new.class_eval("x + 1"), Class.new.class_eval { x + 2 }
