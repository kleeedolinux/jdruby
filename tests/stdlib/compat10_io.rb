# compat10: IO line arguments, sysread/readpartial buffers, File.lutime,
# Process::Status.wait, Regexp::TimeoutError, String justify/delete_prefix/reverse!/ascii_only?
require "tempfile"
r, w = IO.pipe
w.write("hello\nworld\n")
w.close
begin
  r.gets("\n", 1, 2)
rescue ArgumentError => e
  p e.message
end
lim = Object.new
def lim.to_int = 3
p r.gets(lim)
b = +"existing content"
p r.readpartial(0, b).equal?(b), b
p r.readpartial(100)
b = +"x"
begin
  r.readpartial(10, b)
rescue EOFError
  p b
end
r.close
t = Tempfile.new("c10")
t.write("abc")
t.close
File.open(t.path) do |f|
  b = +"keep"
  p f.sysread(0, b), f.sysread(3)
  b = +"x"
  begin
    f.sysread(3, b)
  rescue EOFError
    p b
  end
end
File.lutime(Time.at(1_000_000_000, 123_456, :usec), Time.at(1_000_000_000, 654_321, :usec), t.path)
p File.mtime(t.path).usec, File.atime(t.path).usec
t.unlink
p Process::Status.wait.pid
pid = spawn("true")
st = Process::Status.wait
p st.pid == pid, st.success?
p Regexp::TimeoutError.ancestors.take(3)
p "abc".ljust(5, "あ"), "abc".center(6, "あ").encoding, "abc".encode("US-ASCII").rjust(5, "あ").encoding
p "あ".delete_prefix("\xE3".b.force_encoding("UTF-8")), "あ".delete_suffix("\x82".b.force_encoding("UTF-8"))
s = +""
p s.reverse!.equal?(s)
st = File.stat(__FILE__)
p [st.readable_real?, st.writable_real?, st.executable_real?], File.stat("/dev/null").then { |x| [x.rdev_major, x.rdev_minor] }
begin
  Mutex.new.sleep(-1)
rescue ArgumentError => e
  p e.class
end
p "".encode("UTF-16LE").ascii_only?, "a".encode("UTF-16BE").ascii_only?, "a".ascii_only?
