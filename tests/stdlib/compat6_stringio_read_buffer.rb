# StringIO#read(len, outbuf): outbuf is converted with to_str and must not be frozen,
# even when nothing is read (puma test_null_io conformance).
require "stringio"
class ImplicitStr
  def to_str = "x"
end
[[nil], [0], [1], [5]].each do |(len)|
  [Object.new, "".freeze, ImplicitStr.new, +"buf"].each do |buf|
    io = StringIO.new("")
    begin
      r = io.read(len, buf)
      p [len, buf.class, r]
    rescue => e
      p [len, buf.class, e.class, e.message.sub(/0x\h+/, "XX")]
    end
    io = StringIO.new("abc")
    begin
      r = io.read(len, buf)
      p [len, buf.class, r]
    rescue => e
      p [len, buf.class, e.class, e.message.sub(/0x\h+/, "XX")]
    end
  end
end
