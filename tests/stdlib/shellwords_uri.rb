require "shellwords"
require "uri"
p Shellwords.split(%q{a "b c" d\ e 'f g'}), "it's here".shellescape, %w[a b\ c].shelljoin
u = URI.parse("https://user@example.com:8443/p/a%20th?q=1&r=2#frag")
p u.scheme, u.host, u.port, u.path, u.query, u.fragment, u.userinfo, u.class
p u.to_s, URI.join("http://a.com/b/c", "../d").to_s
p URI.encode_www_form(a: 1, b: "x y"), URI.decode_www_form("a=1&b=x+y")
p URI.encode_www_form_component("a b&c"), URI.decode_www_form_component("a+b%26c")
h = URI::HTTP.build(host: "x.org", path: "/y", query: "z=1")
p h.to_s, h.request_uri
p URI("http://x.org").is_a?(URI::HTTP), URI.extract("see http://a.com and mailto:b@c.d") rescue p $!
p URI.parse("mailto:a@b.c").to, URI::DEFAULT_PARSER.class
begin
  URI.parse("http://a b")
rescue URI::InvalidURIError => e
  p e.class
end
