# sprintf %s with binary / non-UTF-8 arguments: bytes and result encoding as CRuby
def show(s) = puts "#{s.bytes.inspect} #{s.encoding} #{s.valid_encoding?}"
b = "\xff\xfe".b
show(format("%s", b))
show(format("%5s|", b))
show(format("%-5s|", b))
show(format("%s%s", "ab", b))
show(format("x%sy%s", "ab", b))
show(format("%s %s", b, "ab"))
show(format("%.1s", b))
show(format("%3.1s|", b))
show(format("%s", "abc".b))
show(format("%4s", "abc".b))
show(format("%s", "é".b))
show(format("%3s|", "é".b))
o = Object.new
def o.to_s = "\xc3\xa9\xff".b
show(format("%s", o))
show(format("[%s]", o))
show("%s-%s" % [b, b])
show(format("%-4s%s", "é", "z"))
show(format("é%s", "a".b))
begin
  show(format("é%s", b))
rescue => e
  puts e.class
end
show(format("%s".b, "é"))
show(format("%s".b, b))
show(format("%p", b))
show(format("%10p|", "é".b))
