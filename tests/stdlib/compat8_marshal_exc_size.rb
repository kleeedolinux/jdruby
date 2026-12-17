# Marshal.dump of a raised exception stays small (rspec in_sub_process sends it through a pipe
# before the parent reads: a dump over the pipe buffer deadlocks)
def deep(n) = n.zero? ? raise("boom") : deep(n - 1)
begin
  deep(20)
rescue => e
  d = Marshal.dump(e)
  p d.bytesize < 8192
  x = Marshal.load(d)
  p x.class, x.message, x.backtrace.size == e.backtrace.size
  p e.instance_variables, x.instance_variables
end
begin
  obj = Object.new
  def obj.foo = raise
  obj.foo
rescue => e
  p Marshal.dump(e).bytesize < 8192, Marshal.load(Marshal.dump(e)).message
end
