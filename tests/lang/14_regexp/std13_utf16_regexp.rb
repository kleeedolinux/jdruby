# UTF-16/32 regexps on strings of that encoding (ActiveSupport String#blank? ENCODED_BLANKS)
s = "abc".encode("UTF-16LE")
p((/\A[[:space:]]*\z/.match?(s) rescue $!.class))
p((s.split("/") rescue $!.class))
p s.split("b".encode("UTF-16LE")).map { |x| x.encode("UTF-8") }
b = "\x00 ".dup.force_encoding("UTF-16BE")
p Regexp.new("\\A[[:space:]]*\\z".encode("UTF-16BE"), Regexp::FIXEDENCODING).match?(b)
%w[UTF-16LE UTF-16BE UTF-32LE UTF-32BE].each do |e|
  re = Regexp.new("b(.)".encode(e), Regexp::FIXEDENCODING)
  m = re.match("abcd".encode(e))
  p [e, m.begin(0), m[1].encode("UTF-8"), m.pre_match.encode("UTF-8"), re.match?("xyz".encode(e))]
  p "　 \t".encode(e).match?(Regexp.new("\\A[[:space:]]*\\z".encode(e), Regexp::FIXEDENCODING))
end
