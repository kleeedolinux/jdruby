# yield in a class/module body (also inside a block there) is a compile-time SyntaxError
# (actionpack exception_wrapper_test "works with nil backtrace_locations")
["class Foo; yield; end", "module M; yield; end", "1.times { class Y; yield; end }",
 "class Z; 1.times { yield }; end"].each do |c|
  begin
    eval(c)
    p :no_error
  rescue SyntaxError => e
    p [e.class, e.message.include?("Invalid yield"), e.backtrace_locations.nil? || e.backtrace_locations.is_a?(Array)]
  rescue LocalJumpError => e
    p e.class
  end
end
p((eval("class Q; def a = yield; end; Q.new.a { :ok }")))
