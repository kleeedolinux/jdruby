# String#upcase/downcase/capitalize/swapcase (and the ! forms) on a String with invalid
# UTF-8 bytes raise ArgumentError "input string invalid" in CRuby (rb_str_casemap);
# jdruby returned the string unchanged (rack MethodOverride "Invalid string for method").
%i[upcase downcase capitalize swapcase upcase! downcase! capitalize! swapcase!].each do |m|
  s = +"a\xBFb"
  begin
    p [m, s.send(m)]
  rescue ArgumentError => e
    p [m, e.message]
  end
end
p "\xBF".b.upcase, "abc".upcase(:ascii), "a\xBF".upcase(:ascii)
sj = ->(s) { s.b.force_encoding("Shift_JIS").valid_encoding? }
p sj.("Русский текст"), sj.("\xA0"), sj.("\x80"), sj.("\xFD"), sj.("\x81\xD1"), sj.("\x81\x7F")
p "\xA4\xA2".b.force_encoding("EUC-JP").valid_encoding?, "\x80".b.force_encoding("EUC-JP").valid_encoding?, "\xB1".b.force_encoding("Shift_JIS").valid_encoding?
