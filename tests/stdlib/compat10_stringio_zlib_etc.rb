require "stringio"
require "zlib"
require "etc"
# compat10: StringIO line limits/separators, print, open, seek; Zlib::Inflate stream end;
# Etc.sysconf constants; module Ruby

io = StringIO.new("aé\u{1F44D}b\nx")
p io.gets(2), io.gets(1), io.gets(1)
lim = Object.new
def lim.to_int = 2
p StringIO.new("hello").gets(lim)
sj = StringIO.new("あいabc".encode("Shift_JIS"))
p sj.gets(1) == "あ".encode("Shift_JIS"), sj.gets(3).encoding
b = StringIO.new("ab\ncd".b)
p b.gets.encoding
old = $/
$/ = "c"
p StringIO.new("abcde").gets
$/ = old
s = StringIO.new(+"example")
$_ = "blah"
s.print
p s.string
r = StringIO.open(+"x") { |o| o }
p r.closed?, r.string
st = StringIO.new("abc")
[-> { st.seek(0, 5) }, -> { st.truncate(-1) }].each do |l|
  l.call
rescue SystemCallError, IOError => e
  p e.class
end
st.close
begin
  st.seek(0)
rescue IOError => e
  p e.class
end

foo = [120, 156, 75, 203, 207, 7, 0, 2, 130, 1, 69].pack("C*")
z = Zlib::Inflate.new
z << foo << nil
z << "-after"
p z.finish
z = Zlib::Inflate.new
z << foo * 2
p z.finish == "foo" + foo
z = Zlib::Inflate.new
z << foo[0, 5]
begin
  z.finish
rescue Zlib::BufError => e
  p e.class
end
chunks = []
z = Zlib::Inflate.new
z.inflate(Zlib::Deflate.deflate("0" * 100_000)) { |c| chunks << c.bytesize }
p chunks
p Zlib::Inflate.inflate(foo)

p %i[SC_HOST_NAME_MAX SC_LOGIN_NAME_MAX SC_RE_DUP_MAX SC_STREAM_MAX SC_SYMLOOP_MAX SC_TTY_NAME_MAX SC_TZNAME_MAX SC_VERSION].map { |c| Etc.const_get(c) }
p Etc.sysconf(Etc::SC_CHILD_MAX).class, Etc.sysconf(Etc::SC_HOST_NAME_MAX)
p Ruby.class, Ruby::VERSION.equal?(RUBY_VERSION), Ruby::PATCHLEVEL.equal?(RUBY_PATCHLEVEL), Ruby::ENGINE.equal?(RUBY_ENGINE)
