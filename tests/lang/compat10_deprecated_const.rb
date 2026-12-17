# compat10: a deprecated constant reached through a subclass warns (nokogiri
# HTML4::SAX::Parser::ENCODINGS, deprecated in XML::SAX::Parser)
require "stringio"
Warning[:deprecated] = true
class C10A
  X = 1
  deprecate_constant :X
end
class C10B < C10A; end
o = $stderr
$stderr = StringIO.new
v = C10B::X
s = $stderr.string
$stderr = o
p v, s.sub(/\A.*?warning: /, "")
