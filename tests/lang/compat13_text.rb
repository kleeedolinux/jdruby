%w[UTF-16BE UTF-16LE UTF-32BE UTF-32LE].each do |enc|
  s = "äβあ\r\n".encode(enc)
  p [s.chop.encode("UTF-8"), s.upcase.encode("UTF-8"), s.rstrip.encode("UTF-8")]
  symbol = "abc".encode(enc).to_sym
  p [symbol.inspect, symbol.size, symbol.encoding.name, symbol.to_s.encoding.name]
end
wide = "\u{10000}".encode("UTF-16BE")
tail = wide.byteslice(2, 2)
p [wide.end_with?(tail), wide.to_sym.end_with?(tail)]
bad = "a".encode('UTF-16LE').b + "\x00\xD8".b
p bad.force_encoding('UTF-16LE').freeze.scrub("*".encode('UTF-16LE')).encode('UTF-8')
p "abcd".dup.force_encoding("ISO-2022-JP").to_sym.inspect
p ("Å".encode("UTF-16LE").to_c rescue $!.class)
p ("a".encode("EUC-JP").upto("z".dup.force_encoding("ISO-2022-JP")) {} rescue $!.class)
p ("   \xDFabc".lstrip rescue $!.class)
p ("abc\xDF   ".rstrip rescue $!.class)
p ("abc".delete("\xFF") rescue $!.class)
s = +"abc"
p (s.sub!(//) { s << 'x' } rescue $!.class)
m = Module.new
name = "Constantλ".encode("EUC-JP")
m.const_set(name, 123)
p [m.const_get(name), m.const_defined?(name), !!m.const_source_location(name)]
