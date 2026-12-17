# rspec-support in_sub_process shape: fork, child loads a file that raises, sends the
# exception and the result through pipes, exit!; the parent waitpids then reads
require "tempfile"
f = Tempfile.new("source.rb")
f.write("obj = Object.new\n\ndef obj.foo = raise\n\nobj.foo\n")
f.close
er, ew = IO.pipe
rr, rw = IO.pipe
[er, ew, rr, rw].each(&:binmode)
pid = Process.fork do
  exc = nil
  res = begin
    load(f.path)
  rescue Exception => e
    exc = e
    nil
  end
  ew.write Marshal.dump(exc)
  er.close; ew.close
  rw.write Marshal.dump(res)
  rr.close; rw.close
  exit!
end
ew.close
rw.close
Process.waitpid(pid)
e = Marshal.load(er.read)
p e.class, e.message, e.backtrace.first[/:\d+:in .*/]
p Marshal.load(rr.read)
