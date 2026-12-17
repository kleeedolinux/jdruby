# sprintf %c in the format string's encoding; huge precision (CRuby 4.0.9)
r = format("%c".dup.force_encoding("euc-jp"), 9415601)
p r.encoding, r.bytes, r == "é".encode("EUC-JP")
p((format("%c".encode("US-ASCII"), 1286) rescue [$!.class, $!.message]))
p format("%c".encode("US-ASCII"), 65).encoding
p format("%3c|".dup.force_encoding("Shift_JIS"), 0x82a0).bytes
p((format("%c".dup.force_encoding("ISO-8859-1"), 300) rescue [$!.class, $!.message]))
p format("%c".dup.force_encoding("ISO-8859-1"), 0xe9).bytes
p format("%c", 1286), format("%c", "ش")
p(("%.25555555555555555555555555555555555555s" % "hello" rescue [$!.class, $!.message]))
p(("%.3000000000s" % "hello" rescue [$!.class, $!.message]))
