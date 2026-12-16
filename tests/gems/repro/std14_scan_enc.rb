# String#scan with a literal-string pattern converted to a Regexp (Bundler: "4.0.20".scan("mri_32_31?"))
p "4.0.20".scan("mri_32_31?")
p "4.0.20".scan("4.0")
p "abcabc".scan(/\d+|[a-z]+/)
r = Regexp.new(Regexp.escape("mri_32_31?"))
p [r.source, r.encoding]
p "x".scan(Regexp.new("x", Regexp::IGNORECASE))
