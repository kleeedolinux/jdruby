require "cgi/escape"

part = Object.new
def part.to_str = %q[<a href='&amp;'> " &#x41;]
[:escapeHTML, :unescapeHTML, :h, :escape_html, :unescape_html].each do |name|
  plain = +"abc"
  p [name, CGI.method(name).owner, CGI.send(name, part), CGI.send(name, plain).equal?(plain)]
  p [nil, 7].map { |v| CGI.send(name, v) rescue $!.class }
end
%w[UTF-8 ISO-8859-1 ASCII-8BIT].each do |enc|
  text = "&amp; &#xF9; &#x10ffff; &#xD800; &#65537; &#0; &apos; &amp;lt; &LT; &#x;".force_encoding(enc)
  result = CGI.unescapeHTML(text)
  p [result.encoding, result.bytes]
end
wide = "<&".encode("UTF-16BE")
p CGI.h(wide).bytes
p CGI.unescapeHTML(CGI.h(wide)).bytes
p (CGI.unescape(wide) rescue $!.class)
p CGI.unescapeURIComponent(wide).bytes
