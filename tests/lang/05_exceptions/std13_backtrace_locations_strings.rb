# raise with an explicit String backtrace: #backtrace is it, #backtrace_locations is nil
# (actionpack ExceptionWrapper "works with Windows paths")
begin
  raise ArgumentError, "x", ["c:/path/to/rails/app/controller.rb:27:in 'index'"]
rescue => e
  p e.backtrace, e.backtrace_locations
end
e = RuntimeError.new("y")
e.set_backtrace(["a.rb:1"])
p e.backtrace, e.backtrace_locations
begin
  raise "z"
rescue => e
  p e.backtrace_locations.first.lineno, e.backtrace_locations.first.path == __FILE__
end
locs = caller_locations(0)
e = RuntimeError.new("w")
e.set_backtrace(locs)
p e.backtrace_locations.first.class, e.backtrace.first == locs.first.to_s
# a drive-letter path from class_eval(src, "c:/...", 27)
Object.class_eval "def ms_index; raise IOError; end", "c:/path/to/rails/app/controller.rb", 27
begin
  ms_index
rescue IOError => e
  l = e.backtrace_locations.first
  p [l.path, l.lineno, l.label]
end
