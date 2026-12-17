# compat11: UTF-8 length of invalid sequences, ord on a broken char, index clears $~,
# casecmp? full folding
p "\xF4\x90\x80\x80".length, "a\xF4\x90\x80\x80b".length, "é\xF4\x90\x80\x80è".length
p "\xED\xA0\x80".length, "\xE0\x80\x80".length, "\xC0\xAF".length, "\xF0\x8F\xBF\xBF".length
p "\u{10FFFF}".length, "\u{FFFF}".length, "\u{D7FF}".length, "\u{E000}".length
p "\xF4\x90\x80\x80".chars.size, "\xED\xA0\x80".valid_encoding?, "\xF4\x8F\xBF\xBF".valid_encoding?
begin
  "©".dup.force_encoding("US-ASCII").ord
rescue ArgumentError => e
  p e.message
end
begin
  "\xff".ord
rescue ArgumentError => e
  p e.message
end
p "é".ord, "\xff".b.ord
"a".index(/a/)
s = "blablabla"
s.index(/bla/, s.length + 1)
p $~
p "ß".casecmp?("ss"), "STRASSE".casecmp?("straße"), "a".casecmp?("B")
em = "\x80".b.force_encoding("Emacs-Mule")
p em.valid_encoding?, "a\x81\xa0b".b.force_encoding("Emacs-Mule").valid_encoding?, "\x81".b.force_encoding("Emacs-Mule").valid_encoding?
p "a\x81\xa0b".b.force_encoding("Emacs-Mule").length, em.scrub("?")
p em.encode(invalid: :replace) == "?".encode("Emacs-Mule")
x = +"\xE6\x9D\x94"
p %w[Big5 CP949 Emacs-Mule EUC-JP EUC-KR GB18030 GBK Shift_JIS ISO-8859-1].map { |e| x.force_encoding(e).valid_encoding? }
p "\xA4\xA2".b.force_encoding("GBK").valid_encoding?
