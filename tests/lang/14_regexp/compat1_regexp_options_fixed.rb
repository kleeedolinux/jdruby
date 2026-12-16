# Regexp#options includes FIXEDENCODING (16) when the regexp has a fixed encoding
p /あ/.options, Regexp.new("あ").options, /a/u.options, /a/n.options, /a/.options, /a/i.options
p /あ/.options, /a/mix.options
r = Regexp.new(/あ/.source, /あ/.options)
p [r, r.options, r.encoding, r == /あ/]
p Regexp.new("a", Regexp::FIXEDENCODING).options
p Regexp.union(/あ/, /b/).options
p Marshal.dump(/あ/)
p Marshal.load(Marshal.dump(/あ/)) == /あ/
