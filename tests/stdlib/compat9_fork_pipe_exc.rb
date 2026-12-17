require "tempfile"
f = Tempfile.new("source.rb")
f.write("obj = Object.new\n\ndef obj.foo = raise\n\nobj.foo\n")
f.close
er, ew = IO.pipe
rr, rw = IO.pipe
[er, ew, rr, rw].each(&:binmode)
pid = Process.fork do
  begin
    load(f.path)
  rescue Exception => ex
  end
  d = Marshal.dump(ex)
  $stderr.puts "size>64k" if d.bytesize > 65536
  ew.write d
  er.close
  ew.close
  rw.write Marshal.dump(nil)
  rr.close
  rw.close
  exit!
end
ew.close
rw.close
Process.waitpid(pid)
e = Marshal.load(er.read)
p e.class, e.message, Marshal.load(rr.read)
f.unlink
