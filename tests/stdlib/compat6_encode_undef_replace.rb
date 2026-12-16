# String#encode with undef:/invalid: :replace replaces one character (not each byte) by one
# replacement (rspec-support EncodedString#split / #to_s).
s = "aaaaaaaaaa“aaaaa"
p s.encode("US-ASCII", undef: :replace)
p s.encode("US-ASCII", undef: :replace, replace: "?")
p s.encode("ISO-8859-1", undef: :replace, invalid: :replace)
p "aあいb".encode("Windows-1252", undef: :replace)
p "\xE2\x80".force_encoding("UTF-8").encode("UTF-16LE", invalid: :replace).bytes
p "a\xFFb".encode("US-ASCII", "UTF-8", invalid: :replace, undef: :replace)
p "café".encode("US-ASCII", undef: :replace, replace: "*")
p "x\u{1F600}y".encode("ISO-8859-1", undef: :replace)
p "aaaaaaaaaa“aaaaa".encode("UTF-16LE").encode("US-ASCII", undef: :replace)
p "“".encode("ASCII-8BIT", undef: :replace)
begin
  "“".encode("US-ASCII")
rescue => e
  p [e.class, e.message]
end
