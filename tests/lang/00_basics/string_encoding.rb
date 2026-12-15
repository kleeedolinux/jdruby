def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["héllo".bytes.size, "héllo".chars, "héllo".reverse, "héllo".upcase, "日本".length, "日本".bytesize, "日本"[0], "日本".byteslice(0, 3)] }
t { ["abc".encoding.name, "abc".b.encoding.name, "é".b.length, "é".force_encoding("BINARY").length, "\xff".valid_encoding?, "\xff".scrub("?"), "a\xffb".scrub] }
t { ["é".unpack("U*"), [233].pack("U"), "é".ord, 233.chr(Encoding::UTF_8), "€".encode("UTF-8").bytes, "abc".encode("US-ASCII").encoding.name] }
t { ["Ünïcödé".downcase, "ß".upcase, "ǈ".capitalize, "İ".downcase.length, "ﬁ".upcase, "ÀÉÎ".swapcase] }
t { ["%-6s|" % "日本", "日本".ljust(5, "*"), "日本".center(6), "é".length, "é".grapheme_clusters.length, "🇯🇵".grapheme_clusters.length] }
t { ["a".encoding == Encoding::UTF_8, Encoding::BINARY.name, Encoding::ASCII_8BIT == Encoding::BINARY, "x".force_encoding("ASCII-8BIT") == "x"] }
t { ["héllo".index("l"), "héllo".byteindex("l"), "héllo"[1..2], "héllo".slice(1), "héllo".each_char.map(&:bytesize)] }
