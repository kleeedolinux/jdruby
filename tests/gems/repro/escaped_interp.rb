# rubocop load: ERB's generated source for config/default.yml (line 3910 contains a literal
# backslash before "#{compact,compact!}") is not valid Ruby under jdruby ("unexpected write
# target") because String#dump does not escape "#{" when it follows an escaped backslash.
# CRuby: "\"\\\\\\\#{x}\"" / "\"a\\\#{b}\"" / true
s = "\\\#{x}" # backslash, '#', '{', 'x', '}'
p s.dump
p "a\#{b}".dump
p eval(s.dump) == s
