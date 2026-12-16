# IO#read(len, outbuf) converts outbuf with to_str and rejects frozen buffers before
# reading, also at EOF and for len 0 (puma test_null_io conformance on a Tempfile).
require "tempfile"
class ImplicitStr
  def initialize = (@s = +"zz")
  def to_str = @s
end
Tempfile.create("c6") do |f|
  f.binmode
  [nil, 0, 1].each do |len|
    [Object.new, "".freeze, ImplicitStr.new, +"buf"].each do |buf|
      f.rewind
      begin
        r = f.read(len, buf)
        p [len, buf.class, r]
      rescue => e
        p [len, buf.class, e.class, e.message.sub(/0x\h+/, "XX")]
      end
    end
  end
  f.write("abc")
  f.rewind
  b = ImplicitStr.new
  r = f.read(2, b)
  p [r, b.to_str, r.equal?(b.to_str)]
end
