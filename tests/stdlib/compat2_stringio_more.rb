# StringIO::VERSION, #set_encoding_by_bom, #ungetbyte, #each_codepoint, #pid
# (ruby/spec library/stringio).
require "stringio"
p StringIO::VERSION.class
s = StringIO.new("ab")
p s.set_encoding_by_bom
s = StringIO.new("\xFF\xFE\x00\x00a".b)
p s.set_encoding_by_bom, s.pos
s = StringIO.new("\xEF\xBB\xBFhi".b)
p s.set_encoding_by_bom, s.read
s = StringIO.new(+"abc")
s.read(2)
s.ungetbyte(0x41)
s.ungetbyte("XY")
p s.string, s.pos
p StringIO.new("aé").each_codepoint.to_a, StringIO.new.pid
o = Object.new
buf = +""
o.define_singleton_method(:to_str) { buf }
StringIO.new("example").read(7, o)
p buf
begin
  StringIO.new("example").read(7, Object.new)
rescue TypeError => e
  p e.class
end
begin
  StringIO.new("example").readpartial(7, Object.new)
rescue TypeError => e
  p e.class
end
