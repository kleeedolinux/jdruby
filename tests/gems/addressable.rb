# addressable + public_suffix: parse/normalize IRIs, templates, joins, domain parsing
require "addressable/uri"
require "addressable/template"
u = Addressable::URI.parse("HTTP://www.Example.COM:80/a/../b/ç?q=1#f")
p u.normalize.to_s, u.host, u.port, u.query_values
p Addressable::URI.join("http://a/b/c/d;p?q", "../g").to_s
t = Addressable::Template.new("http://x.com/{user}/repos{?page,per}")
p t.expand(user: "bob", page: 2, per: 30).to_s
p t.extract("http://x.com/al/repos?page=3&per=10")
p Addressable::URI.encode_component("a b&c", Addressable::URI::CharacterClasses::UNRESERVED)
require "public_suffix"
d = PublicSuffix.parse("www.foo.blogspot.co.uk")
p d.tld, d.sld, d.trd, d.domain, PublicSuffix.valid?("x.invalid-tld-zz")
