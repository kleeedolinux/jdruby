# The first backtrace line of an exception raised by `raise` inside an endless singleton
# method of a loaded file names that file (rspec-core SnippetExtractor spec).
require "tempfile"
f = Tempfile.new("c6src.rb")
f.write("obj = Object.new\n\ndef obj.foo = raise\n\nobj.foo\n")
f.close
begin
  load(f.path)
rescue => e
  p e.class
  p e.backtrace.first(3).map { |l| l.sub(f.path, "SRC") }
  p e.backtrace_locations.first(2).map { |l| [l.path == f.path, l.lineno, l.label] }
end
# rspec-support in_sub_process: the child's exception comes back through Marshal
r, w = IO.pipe
pid = fork do
  r.close
  begin
    load(f.path)
  rescue => e
    w.write(Marshal.dump(e))
  end
  w.close
  exit!(0)
end
w.close
e2 = Marshal.load(r.read)
Process.wait(pid)
p e2.class, e2.backtrace&.first(2)&.map { |l| l.sub(f.path, "SRC") }
def bar = raise(ArgumentError, "x")
begin
  bar
rescue => e
  p e.backtrace.first.sub(__FILE__, "THIS")
end
f.unlink
