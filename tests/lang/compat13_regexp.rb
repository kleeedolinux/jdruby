p "helloYOU.".rindex(/YOU\G/, 8)
p "helloYOU.".byterindex(/YOU\G/)
p "éabc".rindex(/a\Gb/, 2)
p "éabc".byterindex(/a\Gb/, 3)
p /[\u{20}-\u{7E}]/.source.encoding.name
p /[\u{20}-\u{7EE}]/.source.encoding.name
p Regexp.allocate.encoding.name
p Regexp.union(/abc/e, /def/e).encoding.name
iso = Encoding::ISO_8859_1
re = Regexp.union("©".encode(iso), "°".encode(iso))
p [re.encoding.name, re.match?("°".encode(iso))]
p ("\x80".dup.force_encoding("UTF-8") =~ /./ rescue $!.class)
p "\u200C\u200D".scan(/[[:word:]]/)
%w[a d u].each do |mod|
  p [Regexp.new("(?#{mod})[[:alpha:]]+").match('aあ').to_a,
     Regexp.new("(?#{mod})\\w+").match('aあ').to_a]
end
def c13_capture
  /(?<part>x)/ =~ "abcx"
  lambda { [Regexp.last_match(:part), (Regexp.last_match(:missing) rescue $!.class)] }.call
end
p c13_capture
"a" =~ /(.)/
p eval('$4294967296')

def c13_literal
  /site/
end
p [c13_literal.equal?(c13_literal), c13_literal.equal?(/site/)]
p eval("/site/", binding, "literal_a.rb").equal?(eval("/site/", binding, "literal_b.rb"))
p eval("/site/", binding, "literal_a.rb").equal?(eval("/site/", binding, "literal_a.rb"))
factory = 'proc { /site/ }'
left = eval(factory, binding, "literal.rb")
right = eval(factory, binding, "literal.rb")
p [left.call.equal?(left.call), left.call.equal?(right.call)]

[/\A(()|x|())*?\z/, /\A(()|x|())*\z/, /\A(?:()|x)*?\z/].each do |pattern|
  data = pattern.match("xxx")
  p [data.to_a, data.offset(1)]
end
p /(x|\2y|())*/.match("xxxyyy").to_a
