# String#scrub with a lambda passed as block (&hex): the replacement is the block's value
# for each invalid byte sequence (puma CommonLogger#write).
hex = ->(str) { str.bytes.map { |byte| "\\x%02X" % byte }.join }
[
  "Jos\xE9".b,
  "Jos\xC3",
  "a\xFF\xFEb",
  "ok",
  "\xE3\x81",
].each do |s|
  m = s.dup.force_encoding(Encoding::UTF_8)
  p m.scrub(&hex)
  p m.scrub { |b| "<#{b.unpack1("H*")}>" }
  p m.scrub("?")
  p m.scrub
  x = m.dup
  x.scrub!(&hex)
  p x
end
p "a\xFFb".force_encoding("UTF-16LE").valid_encoding?
p "Jos\u0001x".gsub(/[\p{Cc}  ](?!\z)/) { |c| "<#{c.ord}>" }
