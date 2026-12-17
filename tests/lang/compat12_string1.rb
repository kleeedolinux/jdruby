r = +""
s = +"hello world"
s.each_byte do |c|
  r << c
  s.insert(0, "<>") if r.size < 3
end
p r
r = +""
s = +"hello world"
s.each_byte { |c| r << c; s.chop! if s.size > 8 }
p r, s
str = "".force_encoding(Encoding::US_ASCII)
str.insert(0, "ありがとう")
p str.encoding, str
str = "ab".force_encoding(Encoding::US_ASCII)
p str.insert(1, "x").encoding
p "\u{876}".encode("utf-16be").dump
p "\u{876}".encode("utf-16le").dump.encoding
p "foo".encode("ISO-8859-1").dump.encoding
p "foo\xE9".force_encoding("windows-1251").dump
p 1.chr.dump.encoding, "a".b.dump.encoding, "é".dump, "é".dump.encoding
p "\u{876}".encode("utf-16be").dump.undump rescue p $!.class
def c12(e, n) = ((+"").encode(e) << n rescue "#{$!.class}: #{$!.message}")
p c12("EUC-JP", 0x81), c12("EUC-JP", 0xA4A2), c12("US-ASCII", 256), c12("US-ASCII", 200).encoding
p c12("ISO-8859-1", 0xE9), c12("Shift_JIS", 0x82A0), c12("EUC-JP", 0x41), c12("UTF-8", 0x3042)
