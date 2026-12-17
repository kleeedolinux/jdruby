# String#inspect of multibyte non-Unicode strings: \x{HEX} per valid character (CRuby 4.0.9)
p "\xA4\xA2a\xA4".force_encoding("EUC-JP")
p "あい".encode("EUC-JP"), "あい".encode("Shift_JIS"), "あい".encode("Windows-31J")
p "中文".encode("GBK"), "中文".encode("GB18030"), "한".encode("EUC-KR"), "中".encode("Big5")
p "é".encode("ISO-8859-1"), "\x82".force_encoding("Shift_JIS"), "a\x8e".force_encoding("EUC-JP")
p ["\xA4\xA2".force_encoding("EUC-JP")]
p({ "あ".encode("EUC-JP") => 1 })
puts "あ".encode("EUC-JP").inspect.encoding
