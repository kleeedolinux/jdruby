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
