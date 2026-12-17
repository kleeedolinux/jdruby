# String#unpack: X*, @ defaults, B/H result encoding (CRuby 4.0.9)
p "abcd".unpack("CCX*C"), "\x01\x02\x03".unpack("CC@C"), "\x01\x02\x03".unpack("CC@*C"), "\x01\x02\x03".unpack("C@2C")
p(("ab".unpack("C X*X") rescue $!.class))
p(("abc".unpack("@4C") rescue $!.class))
p "\xff".b.unpack1("B*").encoding, "\xff".b.unpack1("b4").encoding, "\xab".b.unpack1("H*").encoding, "\xab".b.unpack1("h").encoding
p "\xab\xcd".b.unpack("H*h3B5b*")
