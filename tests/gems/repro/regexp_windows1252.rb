# prawn (text/formatted/line_wrap.rb:157) builds a Regexp from a Windows-1252 string holding
# the soft hyphen "\xAD": jdruby raises RegexpError "invalid code point value".
shy = "­".encode("Windows-1252")
pat = ["[^ \t#{shy}-]+#{shy}", "[^ \t#{shy}-]+", shy].map { |x| x.encode("Windows-1252") }.join("|")
r = Regexp.new(pat)
p r.encoding, r.source.bytesize
s = "hy\xADphen word".dup.force_encoding("Windows-1252")
p s.scan(r).map(&:bytesize)
p Regexp.new("[\xE9]".dup.force_encoding("ISO-8859-1")).match?("caf\xE9".dup.force_encoding("ISO-8859-1"))
