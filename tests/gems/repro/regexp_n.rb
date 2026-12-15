# webrick httputils.rb:472 (rackup/sinatra blocker)
s = (0x80..0xff).map(&:chr).join
r = /([#{Regexp.escape(s)}])/n
p r.encoding, r =~ "a\xA0".b
p(/(?<a>x)(?<b>y)/.named_captures)
