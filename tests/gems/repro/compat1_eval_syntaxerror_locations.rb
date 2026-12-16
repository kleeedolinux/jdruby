# A SyntaxError raised by eval has string backtrace lines but backtrace_locations nil in
# CRuby 4.0.9 (actionpack exception_wrapper_test "#source_extracts works with nil
# backtrace_locations"). CRuby: [SyntaxError, true, nil]; jdruby: locations is an Array.
e = begin
  eval "class Foo; yield; end"
rescue SyntaxError => x
  x
end
p [e.class, e.backtrace.is_a?(Array), e.backtrace_locations]
