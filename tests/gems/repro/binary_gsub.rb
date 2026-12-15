# addressable normalize of "ç" gives "%C3" (drops "%A7"): gsub on a string forced to
# ASCII-8BIT must match byte by byte. CRuby:
# ["\xC3", "\xA7"]
# "%C3%A7x"
# 2
# jdruby: ["ç"], "%C3x", 1 (regexp engine matches a UTF-8 char on a BINARY string; regexp.rs)
s = "çx".dup.force_encoding(Encoding::ASCII_8BIT)
p s.scan(/[^a-z]/)
p s.gsub(/[^a-z]/) { |c| format("%%%02X", c.ord) }
re = Regexp.new("[^a-zA-Z0-9]")
p s.scan(re).size
