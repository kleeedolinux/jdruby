# Rails (ActionDispatch::ExceptionWrapper#build_backtrace, every error response, e.g. a 404):
# Exception#backtrace_locations must return Thread::Backtrace::Location objects, not Strings.
# Reference: [Thread::Backtrace::Location, "m", 4, true]
def m = raise("x")
begin
  m
rescue => e
  l = e.backtrace_locations.first
  p [l.class, l.base_label, l.lineno, l.path == __FILE__]
end
