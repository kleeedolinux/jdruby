# A /n regexp with non-ASCII bytes is fixed to ASCII-8BIT; Regexp.union of such
# regexps compiles as binary (net/imap's RFC3629 patterns: mail's suite did not load).
t = /[\x80-\xBF]/n
a = /\xE0[\xA0-\xBF]#{t}/n
p a.encoding, a.fixed_encoding?, a.options
p /abc/n.fixed_encoding?, /abc/n.options
u = Regexp.union(a, /\xED[\x80-\x9F]#{t}/n)
p u.encoding, u.options, u.match?("\xE0\xA0\x80".b), u.match?("\xED\x80".b)
r = /\xE0/n
p r.to_s.encoding, r.source.encoding, Regexp.new(r.to_s.b).encoding
p (/#{u}+/).encoding
