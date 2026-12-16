s = "aaaaaaaaaa" + "♥".force_encoding("UTF-8") + "aaaaa"
p s.encode("US-ASCII", invalid: :replace, undef: :replace, replace: "?")
p s.encode("ISO-8859-1", invalid: :replace, undef: :replace, replace: "?")
p "\x80".force_encoding("Emacs-Mule").encode("Emacs-Mule", invalid: :replace, undef: :replace, replace: "?")
p "\x80".force_encoding("UTF-8").encode("UTF-8", invalid: :replace, replace: "?")
p "ab\xffc".force_encoding("UTF-8").encode("UTF-8", invalid: :replace)
p "\xE3\x81\x82".force_encoding("EUC-JP").encode("UTF-8", invalid: :replace, undef: :replace) rescue p $!
x = "\xA4\xA2abc".force_encoding("EUC-JP")
p x.encode("US-ASCII", undef: :replace, replace: "?") rescue p $!
p "あい".encode("Windows-1252", undef: :replace)
p "あ".encode("ASCII-8BIT", undef: :replace) rescue p $!
