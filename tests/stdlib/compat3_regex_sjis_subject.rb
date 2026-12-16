# an ASCII regexp on Shift_JIS / EUC-JP strings matches whole characters (faraday Utils.escape)
s = "ア".encode("Shift_JIS")
p s.bytes, s.scan(/[^a-zA-Z0-9]/).map(&:bytes), s.gsub(/[^a-zA-Z0-9 .~_-]/) { |m| "%" + m.unpack("H2" * m.bytesize).join("%").upcase }
e = "アb".encode("EUC-JP")
p e.scan(/./).size, e =~ /b/, e.index("b".encode("EUC-JP"))
w = "表".encode("Windows-31J")
p w.bytes, w =~ /\\/
