# Multibyte non-UTF-8 encodings, transcoding, compatibility errors, undump.
s = "Жaあい漢"
%w[EUC-JP Shift_JIS Windows-31J GBK EUC-KR UTF-16LE UTF-32BE].each do |e|
  t = s.encode(e) rescue (p [e, $!.class]; next)
  p [e, t.length, t.bytesize, t[2].encode("UTF-8"), t.reverse.encode("UTF-8"), t.encode("UTF-8") == s, t.valid_encoding?]
end
p "Жa".encode("Windows-1251").bytes, "\xC6".dup.force_encoding("Windows-1251").encode("UTF-8")
e = "\xA4\xA2".dup.force_encoding("EUC-JP")
p e.length, e.ord, e.codepoints, e.chars.size
begin
  "é" + "あ".encode("EUC-JP")
rescue => x
  p x.class, x.message
end
p ("a" + "あ".encode("EUC-JP")).encoding, ("é" + "a".b).encoding, "é" == "é".b, "a" == "a".b
p '"\\u3042\\x41"'.undump rescue p $!.class
p '"a\\tb\\u{3042 3044}"'.undump, '"\\xE3\\x81\\x82"'.undump.bytes
p /abc/.encoding, /abc/n.encoding, /\xff/n.encoding, /abc/u.encoding, /abc/e.encoding, /abc/s.encoding
p "%-5s|%05.1f|%+x|%#o|%*d|%1$s" % ["ab", 3.14159, 255, 8, 4, 7] rescue p $!
p "%-5s|%05.1f|%+x|%#o|%*d|" % ["ab", 3.14159, 255, 8, 4, 7]
p format("%<a>+8.2f %{b}", a: 1.5, b: "x")
p (1..Float::INFINITY).lazy.slice_when { |a, b| b % 3 == 0 }.first(2)
p [1, 2, 4, 5, 7].chunk_while { |a, b| b == a + 1 }.to_a, (1..6).chunk(&:even?).to_a
p (1..).lazy.flat_map { |x| [x, -x] }.first(4)
