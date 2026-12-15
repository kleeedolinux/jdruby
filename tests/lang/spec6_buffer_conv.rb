# IO::Buffer, the encoding converter, repeated `_` params with a bare super,
# casecmp conversions, Array#fetch_values, Hash#replace defaults (spec6)
Warning[:experimental] = false

b = IO::Buffer.new(8)
p b.size, b.internal?, b.null?
b.set_string("abcdefgh")
p b.get_string(2, 3)
p b.set_value(:u16, 0, 0x4142), b.get_value(:U16, 0), b.get_values([:U8, :U8], 0)
s = b.slice(2, 4)
p s.get_string, s.valid?
s.set_string("XY")
p b.get_string
p b.each(:U8, 6).to_a, b.values(:U8, 0, 2)
p (b & IO::Buffer.for("\x0f")).get_string.bytes.first(3)
p((b.get_string(9) rescue $!.class), (s.set_value(:u32, 2, 1) rescue $!.message))
b.resize(4)
p b.get_string, s.valid?
t = b.transfer
p b.null?, t.size
p IO::Buffer.string(3) { |x| x.set_string("hey") }
p IO::Buffer.for(+"str") { |x| x.readonly? }
p((IO::Buffer.for("ro").set_string("x") rescue $!.class))
x = IO::Buffer.for(+"12345")
p x.slice(1, 2).hexdump

c = Encoding::Converter.new("utf-8", "iso-8859-1")
p c.convert("café").bytes
p c.primitive_convert(+"\xf1abcd", d = +""), d, c.primitive_errinfo
p c.primitive_convert(+"\u{9876}x", d = +""), c.last_error.class, c.last_error.message
c2 = Encoding::Converter.new("EUC-JP", "UTF-8")
p c2.primitive_convert(+"\xa4", +"", nil, nil, partial_input: true)
p c2.primitive_convert(+"\xa2", d2 = +""), d2
p Encoding::Converter.new("ascii", "Big5").convpath.size
p Encoding::Converter.new("utf-8", "us-ascii", undef: :replace).convert("aあb")
p Encoding::Converter.new("utf-8", "us-ascii", xml: :text).convert("<あ>")
p Encoding::Converter.asciicompat_encoding("UTF-16BE")
e = Encoding::Converter.new("utf-8", "ascii")
begin
  e.convert("蝥")
rescue Encoding::UndefinedConversionError => err
  p err.error_char, err.source_encoding_name, err.destination_encoding
end
p "ab".encode("UTF-16").bytes

class ZA; def m(*a) = a; end
class ZB < ZA
  def m(_, _, _ = :o, *_, _) = super
  def n(_, _)
    _ = 7
    super
  end
  def ZA.n(*a) = a
end
class ZA; def n(*a) = a; end
p ZB.new.m(1, 2, 3, 4, 5), ZB.new.n(1, 2)

o = Object.new
def o.to_str = "ABC"
p "abc".casecmp(o), "abc".casecmp?(o), "abc".casecmp(1)
p [10, 20, 30].fetch_values(0, -1), [1].fetch_values(3) { |i| i * 2 }
h = {}
h.replace(Hash.new(5))
p h[:x]
w = Object.new
def w.inspect = 42
p [w]
