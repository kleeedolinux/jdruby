r = Regexp.new("".dup.force_encoding("binary"), Regexp::FIXEDENCODING)
p r.encoding, r.options, r.fixed_encoding?
p Marshal.dump(r)
r = Regexp.new("a".b, Regexp::FIXEDENCODING)
p r.encoding, r.options
r = Regexp.new("".b)
p r.encoding, r.options
r = Regexp.new("\xff".b)
p r.encoding, r.options, Marshal.dump(r)
p Marshal.dump(/a/n), Marshal.dump(/a/), Marshal.dump(Regexp.new("a".encode("us-ascii"), Regexp::FIXEDENCODING))
