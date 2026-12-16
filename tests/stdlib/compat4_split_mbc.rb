# String#split with an empty regexp / string splits by character in multibyte encodings
s = "\x82\xA0\x82\xA2a".dup.force_encoding("Windows-31J")
p s.split(//).map { |c| [c.bytesize, c.encoding.to_s] }
p s.split("").map(&:bytesize)
p s.chars.map(&:bytesize)
e = "\xA4\xB3\xA4\xF3b".dup.force_encoding("EUC-JP")
p e.split(//).map(&:bytesize), e.split(//, 2).map(&:bytesize)
p e.scan(/./).map(&:bytesize)
p "añb".split(//), "añb".split(//, -1)
